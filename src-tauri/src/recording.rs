//! Meeting notes (RFC 001, phase 1): microphone capture, local transcription, model download.
//!
//! Two threads per recording. The capture thread owns the cpal stream (it can't move between
//! threads on every system) and only copies samples into a channel, so the audio callback never
//! waits. The transcription thread resamples to 16 kHz mono, cuts ~30 s pieces at the quietest
//! moment (a hard cut in the middle of a word made Whisper invent text in the spike) and
//! transcribes them with 2 threads, so the call keeps its CPU.
//!
//! The audio stays in memory and is dropped after transcription, unless the person asked to
//! keep it. Nothing here goes to the network except the model download.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

use crate::notes::{self, Meeting, Segment};

const RATE: usize = 16_000;
const PIECE: usize = 30 * RATE;
/// Where to look for a quiet moment before the end of a piece.
const LOOKBACK: usize = 5 * RATE;
const WINDOW: usize = RATE / 5;
/// Pieces quieter than this are skipped: Whisper tends to invent words in silence.
const SILENCE_RMS: f32 = 0.002;
const THREADS: i32 = 2;

/// Model sizes offered to the person (RFC 001, section 7.1; `tiny` makes too many mistakes in
/// Portuguese, and `large` is too heavy to run during a call).
pub const MODELS: [&str; 3] = ["base", "small", "medium"];

fn model_file(app: &AppHandle, size: &str) -> Result<PathBuf, String> {
    if !MODELS.contains(&size) {
        return Err(format!("Unknown model: {size}"));
    }
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?.join("models");
    Ok(dir.join(format!("ggml-{size}.bin")))
}

fn notes_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let docs = app.path().document_dir().map_err(|e| e.to_string())?;
    Ok(docs.join("Desktchi").join("reunioes"))
}

// ---- Model download ----

#[derive(Default)]
pub struct Download {
    size: Mutex<Option<String>>,
    done: AtomicU64,
    total: AtomicU64,
}

#[derive(Serialize)]
pub struct ModelStatus {
    downloaded: bool,
    downloading: bool,
    done: u64,
    total: u64,
}

#[tauri::command]
pub fn model_status(app: AppHandle, size: String, dl: tauri::State<Arc<Download>>) -> Result<ModelStatus, String> {
    let downloading = dl.size.lock().unwrap().as_deref() == Some(size.as_str());
    Ok(ModelStatus {
        downloaded: model_file(&app, &size)?.exists(),
        downloading,
        done: if downloading { dl.done.load(Ordering::Relaxed) } else { 0 },
        total: if downloading { dl.total.load(Ordering::Relaxed) } else { 0 },
    })
}

/// Downloads a Whisper model once, only when the person turns notes on.
#[tauri::command]
pub async fn download_model(app: AppHandle, size: String, dl: tauri::State<'_, Arc<Download>>) -> Result<(), String> {
    let path = model_file(&app, &size)?;
    if path.exists() {
        return Ok(());
    }
    {
        let mut current = dl.size.lock().unwrap();
        if current.is_some() {
            return Err("A model is already downloading.".into());
        }
        *current = Some(size.clone());
    }
    let dl = Arc::clone(&dl);
    let result = tauri::async_runtime::spawn_blocking({
        let dl = Arc::clone(&dl);
        move || fetch_model(&size, &path, &dl)
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|r| r);
    *dl.size.lock().unwrap() = None;
    result
}

fn fetch_model(size: &str, path: &Path, dl: &Download) -> Result<(), String> {
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    let url = format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-{size}.bin");
    let agent = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(20)).build();
    let response = agent
        .get(&url)
        .call()
        .map_err(|e| format!("Could not download the model: {e}"))?;
    let total: u64 = response.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0);
    dl.total.store(total, Ordering::Relaxed);
    dl.done.store(0, Ordering::Relaxed);
    // A partial file never looks like a model: it gets its real name only when complete.
    let part = path.with_extension("part");
    let mut out = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut reader = response.into_reader();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("The download stopped: {e}"))?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        dl.done.fetch_add(n as u64, Ordering::Relaxed);
    }
    out.sync_all().map_err(|e| e.to_string())?;
    let done = dl.done.load(Ordering::Relaxed);
    if total > 0 && done != total {
        let _ = std::fs::remove_file(&part);
        return Err("The download was incomplete. Try again.".into());
    }
    std::fs::rename(&part, path).map_err(|e| e.to_string())
}

// ---- Recording ----

#[derive(Deserialize)]
pub struct MeetingInfo {
    title: String,
    /// Local date and time, from the webview, which knows the person's time zone.
    date: String,
    start: String,
    attendees: Vec<String>,
}

struct Active {
    meeting: MeetingInfo,
    started: Instant,
    keep_audio: bool,
    stop: Arc<AtomicBool>,
    capture: JoinHandle<Result<(), String>>,
    transcriber: JoinHandle<Transcript>,
}

#[derive(Default)]
struct Transcript {
    segments: Vec<(u32, String)>,
    audio: Vec<f32>,
    error: Option<String>,
}

#[derive(Default)]
pub struct Recorder {
    active: Mutex<Option<Active>>,
    last_note: Mutex<Option<PathBuf>>,
}

#[derive(Serialize)]
pub struct RecordingStatus {
    recording: bool,
    seconds: u64,
    title: Option<String>,
}

#[tauri::command]
pub fn recording_status(rec: tauri::State<Arc<Recorder>>) -> RecordingStatus {
    let active = rec.active.lock().unwrap();
    RecordingStatus {
        recording: active.is_some(),
        seconds: active.as_ref().map_or(0, |a| a.started.elapsed().as_secs()),
        title: active.as_ref().map(|a| a.meeting.title.clone()),
    }
}

#[tauri::command]
pub fn start_recording(
    app: AppHandle,
    meeting: MeetingInfo,
    model: String,
    keep_audio: bool,
    rec: tauri::State<Arc<Recorder>>,
) -> Result<(), String> {
    let mut active = rec.active.lock().unwrap();
    if active.is_some() {
        return Err("Already taking notes.".into());
    }
    let model_path = model_file(&app, &model)?;
    if !model_path.exists() {
        return Err("The transcription model is not downloaded yet.".into());
    }
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    let (ready_tx, ready_rx) = mpsc::channel();
    let capture = std::thread::spawn({
        let stop = Arc::clone(&stop);
        move || capture(tx, stop, ready_tx)
    });
    // Fail now, while the person is looking, if there is no microphone.
    match ready_rx.recv_timeout(Duration::from_secs(10)) {
        Ok(Ok(rate_channels)) => {
            let transcriber = std::thread::spawn(move || transcribe(&model_path, rx, rate_channels, keep_audio));
            *active = Some(Active { meeting, started: Instant::now(), keep_audio, stop, capture, transcriber });
            drop(active);
            set_tray(&app, true);
            Ok(())
        }
        Ok(Err(e)) => Err(e),
        Err(_) => {
            stop.store(true, Ordering::Relaxed);
            Err("The microphone did not answer.".into())
        }
    }
}

/// Stops, finishes the transcription and saves the note. Returns the note's file name.
#[tauri::command]
pub async fn stop_recording(app: AppHandle, rec: tauri::State<'_, Arc<Recorder>>) -> Result<String, String> {
    let Some(active) = rec.active.lock().unwrap().take() else {
        return Err("Not taking notes.".into());
    };
    set_tray(&app, false);
    let dir = notes_dir(&app)?;
    let rec = Arc::clone(&rec);
    tauri::async_runtime::spawn_blocking(move || {
        active.stop.store(true, Ordering::Relaxed);
        let capture_error = active.capture.join().map_err(|_| "The recording crashed.".to_string())?.err();
        let transcript = active.transcriber.join().map_err(|_| "The transcription crashed.".to_string())?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let m = &active.meeting;
        let path = notes::note_path(&dir, &m.date, &m.title);
        let segments: Vec<_> = transcript.segments.iter().map(|(at, text)| Segment { at: *at, text }).collect();
        let note = notes::render(
            &Meeting { title: &m.title, date: &m.date, start: &m.start, attendees: &m.attendees, warned_attendees: true },
            &segments,
        );
        std::fs::write(&path, note).map_err(|e| e.to_string())?;
        if active.keep_audio {
            write_wav(&path.with_extension("wav"), &transcript.audio)?;
        }
        *rec.last_note.lock().unwrap() = Some(path.clone());
        if let Some(e) = transcript.error.or(capture_error) {
            return Err(format!("The note was saved, but something went wrong: {e}"));
        }
        Ok(path.file_name().unwrap().to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Opens the last saved note in the system's default app. Takes no path from the webview.
#[tauri::command]
pub fn open_last_note(rec: tauri::State<Arc<Recorder>>) -> Result<(), String> {
    let path = rec.last_note.lock().unwrap().clone().ok_or("No note saved yet.")?;
    open_path(&path)
}

#[cfg(target_os = "macos")]
fn open_path(path: &Path) -> Result<(), String> {
    std::process::Command::new("open").arg(path).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(target_os = "windows")]
fn open_path(path: &Path) -> Result<(), String> {
    // explorer.exe opens a file with its default app without going through a shell.
    std::process::Command::new("explorer").arg(path).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn open_path(_path: &Path) -> Result<(), String> {
    Err("Opening notes is not supported on this system.".into())
}

fn set_tray(app: &AppHandle, recording: bool) {
    if let Some(tray) = app.tray_by_id("main") {
        let _ = tray.set_tooltip(Some(if recording { "Desktchi · taking notes" } else { "Desktchi" }));
        #[cfg(target_os = "macos")]
        let _ = tray.set_title(if recording { Some("● REC") } else { None });
    }
    let _ = app.emit("recording-changed", recording);
}

fn capture(tx: Sender<Vec<f32>>, stop: Arc<AtomicBool>, ready: Sender<Result<(usize, usize), String>>) -> Result<(), String> {
    let fail = |e: String| {
        let _ = ready.send(Err(e.clone()));
        Err(e)
    };
    let host = cpal::default_host();
    let Some(device) = host.default_input_device() else { return fail("No microphone found.".into()) };
    let config = match device.default_input_config() {
        Ok(c) => c,
        Err(e) => return fail(format!("The microphone can't be used: {e}")),
    };
    let rate_channels = (config.sample_rate() as usize, config.channels() as usize);
    let failed = Arc::new(Mutex::new(None::<String>));
    let on_error = {
        let failed = Arc::clone(&failed);
        move |e: cpal::Error| *failed.lock().unwrap() = Some(e.to_string())
    };
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => {
            let tx = tx.clone();
            device.build_input_stream(config.into(), move |d: &[f32], _: &_| { let _ = tx.send(d.to_vec()); }, on_error, None)
        }
        cpal::SampleFormat::I16 => {
            let tx = tx.clone();
            device.build_input_stream(
                config.into(),
                move |d: &[i16], _: &_| { let _ = tx.send(d.iter().map(|&s| s as f32 / 32768.0).collect()); },
                on_error,
                None,
            )
        }
        cpal::SampleFormat::U16 => {
            let tx = tx.clone();
            device.build_input_stream(
                config.into(),
                move |d: &[u16], _: &_| { let _ = tx.send(d.iter().map(|&s| (s as f32 - 32768.0) / 32768.0).collect()); },
                on_error,
                None,
            )
        }
        f => return fail(format!("Unsupported microphone format: {f:?}")),
    };
    let stream = match stream {
        Ok(s) => s,
        Err(e) => return fail(format!("The microphone can't be used: {e}")),
    };
    if let Err(e) = stream.play() {
        return fail(format!("The microphone can't be used: {e}"));
    }
    let _ = ready.send(Ok(rate_channels));
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(100));
    }
    drop(stream);
    drop(tx); // ends the transcription loop
    let error = failed.lock().unwrap().take();
    error.map_or(Ok(()), Err)
}

/// Mono by averaging channels, 16 kHz by linear interpolation: enough for Whisper.
struct Resampler {
    rate: usize,
    channels: usize,
    pos: f64,
    prev: f32,
}

impl Resampler {
    fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let mono: Vec<f32> = input.chunks(self.channels).map(|f| f.iter().sum::<f32>() / f.len() as f32).collect();
        let step = self.rate as f64 / RATE as f64;
        // `pos` is relative to `prev`, the last sample of the previous call (index -1 here).
        while self.pos < mono.len() as f64 {
            let i = self.pos.floor() as isize;
            let frac = (self.pos - i as f64) as f32;
            let a = if i < 0 { self.prev } else { mono[i as usize] };
            let b = mono.get((i + 1) as usize).copied().unwrap_or(a);
            out.push(a + (b - a) * frac);
            self.pos += step;
        }
        self.pos -= mono.len() as f64;
        if let Some(&last) = mono.last() {
            self.prev = last;
        }
    }
}

fn rms(s: &[f32]) -> f32 {
    if s.is_empty() {
        return 0.0;
    }
    (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt()
}

/// Where to end a piece: the quietest 0.2 s in its last 5 s.
fn cut_point(audio: &[f32]) -> usize {
    if audio.len() < PIECE {
        return audio.len();
    }
    let from = PIECE - LOOKBACK;
    (from..PIECE - WINDOW)
        .step_by(WINDOW / 2)
        .min_by(|&a, &b| rms(&audio[a..a + WINDOW]).total_cmp(&rms(&audio[b..b + WINDOW])))
        .map_or(PIECE, |i| i + WINDOW / 2)
}

fn transcribe(model: &Path, rx: Receiver<Vec<f32>>, (rate, channels): (usize, usize), keep_audio: bool) -> Transcript {
    let mut out = Transcript::default();
    let ctx = match WhisperContext::new_with_params(model, WhisperContextParameters::default()) {
        Ok(c) => c,
        Err(e) => {
            out.error = Some(format!("could not load the model ({e})"));
            // Keep draining, so the capture thread is never blocked.
            for _ in rx {}
            return out;
        }
    };
    let mut state = match ctx.create_state() {
        Ok(s) => s,
        Err(e) => {
            out.error = Some(format!("could not start the transcription ({e})"));
            for _ in rx {}
            return out;
        }
    };
    let mut resampler = Resampler { rate, channels, pos: 0.0, prev: 0.0 };
    let mut pending = Vec::new();
    let mut offset = 0usize; // samples already transcribed
    let mut run = |piece: &[f32], offset: usize, out: &mut Transcript| {
        if keep_audio {
            out.audio.extend_from_slice(piece);
        }
        if rms(piece) < SILENCE_RMS {
            return;
        }
        let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        p.set_language(Some("pt"));
        p.set_n_threads(THREADS);
        p.set_no_context(true);
        p.set_suppress_blank(true);
        p.set_suppress_nst(true); // "[MÚSICA DE FUNDO]" and similar
        p.set_print_progress(false);
        p.set_print_realtime(false);
        p.set_print_special(false);
        p.set_print_timestamps(false);
        if let Err(e) = state.full(p, piece) {
            out.error.get_or_insert(e.to_string());
            return;
        }
        for seg in state.as_iter() {
            let text = seg.to_str_lossy().map(|t| t.trim().to_string()).unwrap_or_default();
            if text.is_empty() || seg.no_speech_probability() > 0.8 {
                continue;
            }
            let at = (offset / RATE) as u32 + (seg.start_timestamp().max(0) / 100) as u32;
            out.segments.push((at, text));
        }
    };
    for samples in rx {
        resampler.push(&samples, &mut pending);
        while pending.len() >= PIECE {
            let cut = cut_point(&pending);
            run(&pending[..cut], offset, &mut out);
            offset += cut;
            pending.drain(..cut);
        }
    }
    if pending.len() > RATE / 2 {
        run(&pending, offset, &mut out);
    }
    out
}

fn write_wav(path: &Path, audio: &[f32]) -> Result<(), String> {
    let spec = hound::WavSpec { channels: 1, sample_rate: RATE as u32, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(path, spec).map_err(|e| e.to_string())?;
    for &s in audio {
        w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16).map_err(|e| e.to_string())?;
    }
    w.finalize().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampler_turns_48k_stereo_into_16k_mono() {
        let mut r = Resampler { rate: 48_000, channels: 2, pos: 0.0, prev: 0.0 };
        let mut out = Vec::new();
        // One second, sent in uneven pieces like a real audio callback.
        let second: Vec<f32> = (0..48_000).flat_map(|i| [i as f32, i as f32 + 2.0]).collect();
        for piece in second.chunks(1_000) {
            r.push(piece, &mut out);
        }
        assert_eq!(out.len(), 16_000);
        // Channels averaged, every third frame kept.
        assert_eq!(&out[..3], &[1.0, 4.0, 7.0]);
        assert_eq!(out[15_999], 47_998.0);
    }

    #[test]
    fn resampler_keeps_odd_rates_in_step() {
        let mut r = Resampler { rate: 44_100, channels: 1, pos: 0.0, prev: 0.0 };
        let mut out = Vec::new();
        for piece in vec![0.5f32; 44_100 * 3].chunks(441) {
            r.push(piece, &mut out);
        }
        assert!((out.len() as i64 - 48_000).abs() <= 1, "{}", out.len());
    }

    #[test]
    fn cuts_at_the_quietest_moment_near_the_end() {
        let mut audio = vec![0.3f32; PIECE + RATE];
        let quiet = PIECE - 3 * RATE;
        audio[quiet..quiet + RATE / 2].fill(0.0);
        let cut = cut_point(&audio);
        assert!(cut > quiet && cut < quiet + RATE / 2, "cut at {cut}, quiet at {quiet}");
    }

    #[test]
    fn short_audio_is_one_piece() {
        assert_eq!(cut_point(&vec![0.1; RATE]), RATE);
    }

    /// The whole transcription path with a real model. Not run by default: it needs a model and
    /// a WAV on disk, e.g. from the spike in docs/spikes/001-transcricao-local.md:
    /// DESKTCHI_MODEL=ggml-small.bin DESKTCHI_WAV=reuniao.wav cargo test -- --ignored transcribes
    #[test]
    #[ignore]
    fn transcribes_a_wav_with_a_real_model() {
        let model = std::env::var("DESKTCHI_MODEL").expect("DESKTCHI_MODEL");
        let mut wav = hound::WavReader::open(std::env::var("DESKTCHI_WAV").expect("DESKTCHI_WAV")).unwrap();
        let spec = wav.spec();
        let samples: Vec<f32> = wav.samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect();
        let (tx, rx) = mpsc::channel();
        // Like a microphone: small blocks at the file's own rate.
        for block in samples.chunks(1024) {
            tx.send(block.to_vec()).unwrap();
        }
        drop(tx);
        let t = transcribe(Path::new(&model), rx, (spec.sample_rate as usize, spec.channels as usize), false);
        assert!(t.error.is_none(), "{:?}", t.error);
        let times: Vec<u32> = t.segments.iter().map(|s| s.0).collect();
        assert!(times.windows(2).all(|w| w[0] <= w[1]), "{times:?}");
        let text: String = t.segments.iter().map(|s| format!("[{}] {}\n", s.0, s.1)).collect();
        println!("{text}");
        assert!(!text.contains("MÚSICA"), "{text}");
        assert!(*times.last().unwrap() as usize >= samples.len() / spec.channels as usize / spec.sample_rate as usize - 40);
    }

    #[test]
    fn only_known_models() {
        assert!(MODELS.contains(&"small"));
        assert!(!MODELS.contains(&"../../x"));
    }
}
