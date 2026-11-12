//! Local Phonon-2 dictation. Capture and inference never block the window thread.
use anyhow::{Context, Result};
use crossbeam_channel::{unbounded, Receiver, Sender};
use phonon::{
    audio,
    engine::{Engine, Precision},
    fermion, mic, text,
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

const MODEL_NOTICE: &str = include_str!("../assets/phonon-2/NOTICE");
const MODEL_LICENSE: &str = include_str!("../assets/phonon-2/LICENSE-WEIGHTS-CC-BY-4.0.txt");
const MODEL: &[u8] = include_bytes!("../.local/models/phonon-2.bps.tar.zst");

pub fn info() -> String {
    format!("Phonon-2 by Fermion Research · CC-BY-4.0. Rust/Candle runtime: phonon-rs 0.1.3 (Apache-2.0). Local streaming dictation; audio is never uploaded.\n\n{MODEL_NOTICE}\n\n{MODEL_LICENSE}")
}

pub enum Event {
    Listening(u64),
    Text {
        session: u64,
        text: String,
        final_segment: bool,
    },
    Finishing(u64),
    Done(u64),
    Error(u64, String),
}
struct Decode {
    session: u64,
    samples: Vec<f32>,
    rate: usize,
    final_segment: bool,
    done: bool,
    partial_pending: Arc<AtomicBool>,
}
pub struct Client {
    tx: Sender<Decode>,
    pub events: Receiver<Event>,
    events_tx: Sender<Event>,
    recording: Arc<AtomicBool>,
    partial_pending: Arc<AtomicBool>,
}
impl Client {
    pub fn new() -> Self {
        // Final audio is bounded by the two-minute session limit. Never block capture
        // behind a decoder: release/focus loss must close the microphone promptly.
        let (tx, rx) = unbounded::<Decode>();
        let (events_tx, events) = unbounded();
        let notify = events_tx.clone();
        std::thread::spawn(move || {
            let mut engine = None;
            while let Ok(job) = rx.recv() {
                let result = (|| -> Result<()> {
                    if !job.samples.is_empty() {
                        if engine.is_none() {
                            engine = Some(load_engine()?);
                        }
                        let samples = audio::resample(job.samples, job.rate)?;
                        let words = engine.as_ref().unwrap().transcribe(&samples, 30.)?;
                        let line = if mic::plausible(&words, 0.5) {
                            text::join(&words)
                        } else {
                            String::new()
                        };
                        let _ = notify.send(Event::Text {
                            session: job.session,
                            text: line,
                            final_segment: job.final_segment,
                        });
                    }
                    if job.done {
                        let _ = notify.send(Event::Done(job.session));
                    }
                    Ok(())
                })();
                if !job.final_segment {
                    job.partial_pending.store(false, Ordering::Release);
                }
                if let Err(error) = result {
                    let _ = notify.send(Event::Error(job.session, format!("Speech: {error:#}")));
                }
            }
        });
        Self {
            tx,
            events,
            events_tx,
            recording: Arc::new(AtomicBool::new(false)),
            partial_pending: Arc::new(AtomicBool::new(false)),
        }
    }
    pub fn start(&mut self, session: u64) {
        self.stop();
        let recording = Arc::new(AtomicBool::new(true));
        self.recording = recording.clone();
        let tx = self.tx.clone();
        let events = self.events_tx.clone();
        let pending = self.partial_pending.clone();
        std::thread::spawn(move || {
            if let Err(error) = capture(session, &recording, &tx, &events, &pending) {
                let _ = events.send(Event::Error(session, format!("Microphone: {error:#}")));
            }
            recording.store(false, Ordering::Release);
        });
    }
    pub fn stop(&self) {
        self.recording.store(false, Ordering::Release);
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        self.stop();
    }
}

fn load_engine() -> Result<Engine> {
    let files = fermion::load_archive(MODEL).context("unpacking embedded Phonon-2")?;
    Engine::from_files(files, false, Precision::F32)
}

struct Segment {
    samples: Vec<f32>,
    pos: usize,
    voiced: usize,
    last_voice: usize,
    vad: mic::Vad,
    rate: usize,
}
impl Segment {
    fn new(rate: usize) -> Self {
        Self {
            samples: vec![],
            pos: 0,
            voiced: 0,
            last_voice: 0,
            vad: mic::Vad::new(rate, None),
            rate,
        }
    }
    fn push(&mut self, samples: Vec<f32>) {
        self.samples.extend(samples);
        let win = self.rate / 50;
        while self.pos + win <= self.samples.len() {
            let n = self.vad.frame(&self.samples[self.pos..self.pos + win]);
            self.voiced += n;
            self.pos += win;
            if n > 0 {
                self.last_voice = self.pos;
            }
        }
        // Retain 300 ms before onset; silence must not grow without bound.
        if self.voiced == 0 && self.samples.len() > self.rate * 3 / 10 {
            let drop = self.samples.len() - self.rate * 3 / 10;
            self.samples.drain(..drop);
            self.pos = self.pos.saturating_sub(drop);
        }
    }
    fn has_speech(&self) -> bool {
        self.voiced >= 13
    }
    fn complete(&self) -> bool {
        self.voiced > 0
            && (self.samples.len().saturating_sub(self.last_voice) >= self.rate * 7 / 10
                || self.samples.len() >= self.rate * 30)
    }
}
fn capture(
    session: u64,
    recording: &AtomicBool,
    tx: &Sender<Decode>,
    events: &Sender<Event>,
    pending: &Arc<AtomicBool>,
) -> Result<()> {
    let cap = mic::Capture::open(None)?;
    let rate = cap.rate;
    let _ = events.send(Event::Listening(session));
    let mut seg = Segment::new(rate);
    let started = Instant::now();
    let mut partial_at = Instant::now();
    let enqueue = |samples, final_segment, done| Decode {
        session,
        samples,
        rate,
        final_segment,
        done,
        partial_pending: pending.clone(),
    };
    while recording.load(Ordering::Acquire) && started.elapsed() < Duration::from_secs(120) {
        std::thread::sleep(Duration::from_millis(40));
        if let Some(error) = cap.error() {
            anyhow::bail!("{error}");
        }
        seg.push(cap.take());
        if seg.complete() {
            if seg.has_speech() {
                tx.send(enqueue(std::mem::take(&mut seg.samples), true, false))?;
            }
            seg = Segment::new(rate);
        } else if seg.has_speech()
            && partial_at.elapsed() >= Duration::from_millis(700)
            && !pending.swap(true, Ordering::AcqRel)
        {
            if tx
                .try_send(enqueue(seg.samples.clone(), false, false))
                .is_err()
            {
                pending.store(false, Ordering::Release);
            }
            partial_at = Instant::now();
        }
    }
    seg.push(cap.finish(Duration::ZERO));
    let _ = events.send(Event::Finishing(session));
    let samples = if seg.has_speech() {
        seg.samples
    } else {
        vec![]
    };
    tx.send(enqueue(samples, true, true))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "opens the system microphone; run explicitly"]
    fn microphone_capture_opens_and_stops() {
        let cap = mic::Capture::open(None).unwrap();
        assert!(cap.rate >= 16000);
        std::thread::sleep(Duration::from_millis(200));
        assert!(cap.error().is_none());
        let samples = cap.finish(Duration::ZERO);
        assert!(!samples.is_empty());
        assert!(samples.iter().all(|s| s.is_finite()));
    }
    #[test]
    fn silence_is_bounded_and_does_not_decode() {
        let mut seg = Segment::new(16000);
        for _ in 0..100 {
            seg.push(vec![0.; 320]);
        }
        assert_eq!(seg.samples.len(), 4800);
        assert!(!seg.has_speech());
        assert!(!seg.complete());
    }
    #[test]
    fn embedded_model_loads_and_transcribes_silence() {
        let engine = load_engine().unwrap();
        let words = engine.transcribe(&vec![0.; 16000], 30.).unwrap();
        assert!(!mic::plausible(&words, 0.5), "{}", text::join(&words));
        if let Some(path) = std::env::var_os("FIELD_SPEECH_TEST_AUDIO") {
            let samples = audio::load(std::path::Path::new(&path)).unwrap();
            let mut seg = Segment::new(16000);
            for chunk in samples.chunks(640) {
                seg.push(chunk.to_vec());
            }
            seg.push(vec![0.; 16000]);
            assert!(seg.has_speech());
            assert!(seg.complete());
            let words = engine.transcribe(&seg.samples, 30.).unwrap();
            let line = text::join(&words);
            println!("Embedded Phonon-2 fixture transcript: {line}");
            assert!(line.to_lowercase().contains("country"), "{line}");
        }
    }
}
