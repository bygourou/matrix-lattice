//! Microphone capture and speaker playback through `cpal`.
//!
//! cpal streams are not `Send` on every OS, so each stream lives on its own thread: the thread
//! opens the device, builds the stream, plays it and then waits for its stop command. The
//! caller keeps a channel to that thread and the state the thread shares with it. Open errors
//! come back through a channel before `start` or `play` returns.
//!
//! Not unit-tested: CI and the sandbox have no audio device. The logic the streams rely on
//! (playback position, resampling, recording status) is tested in [`super::stream`].
//!
//! Compiled only with the `audio` feature. It needs the system audio headers (ALSA on Linux).

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, Host, SampleFormat, SizedSample, StreamConfig, SupportedStreamConfig};

use super::stream::{
    Cursor, Playback, PlaybackEngine, PlaybackStatus, Player, Recorder, Recording, RecordingStatus,
    recording_status, resample_linear,
};
use super::{AudioError, Pcm, VoiceClip, VoiceEncoder};

/// Records from a microphone with cpal.
pub struct CpalRecorder;

/// Plays audio on a speaker with cpal.
pub struct CpalPlayer;

/// Messages from a [`CpalRecording`] to its thread.
enum Feed {
    /// Interleaved samples from the input callback.
    Samples(Vec<f32>),
    /// Finish the recording and return the clip.
    Stop,
    /// Stop and discard the audio.
    Cancel,
}

impl Recorder for CpalRecorder {
    fn start(&self, device: Option<&str>) -> Result<Box<dyn Recording>, AudioError> {
        let device = device.map(str::to_owned);
        let (feed_tx, feed_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let status = Arc::new(Mutex::new(RecordingStatus::default()));
        let callback_tx = feed_tx.clone();
        let thread_status = Arc::clone(&status);
        let handle = std::thread::Builder::new()
            .name("audio-record".to_owned())
            .spawn(move || record_thread(device, callback_tx, feed_rx, ready_tx, thread_status))
            .map_err(thread_error)?;
        await_ready(ready_rx)?;
        Ok(Box::new(CpalRecording {
            feed: feed_tx,
            status,
            handle: Some(handle),
        }))
    }
}

/// A recording on its own thread. Dropping it without `stop` or `cancel` discards the audio.
struct CpalRecording {
    feed: Sender<Feed>,
    status: Arc<Mutex<RecordingStatus>>,
    handle: Option<JoinHandle<Result<VoiceClip, AudioError>>>,
}

impl CpalRecording {
    /// Sends the final command and waits for the thread to return its outcome.
    fn finish(&mut self, command: Feed) -> Result<VoiceClip, AudioError> {
        let _ = self.feed.send(command);
        match self.handle.take() {
            Some(handle) => handle
                .join()
                .unwrap_or_else(|_| Err(AudioError::Codec("audio thread panicked".to_owned()))),
            None => Err(AudioError::Empty),
        }
    }
}

impl Recording for CpalRecording {
    fn status(&self) -> RecordingStatus {
        lock(&self.status).clone()
    }

    fn stop(self: Box<Self>) -> Result<VoiceClip, AudioError> {
        let mut this = *self;
        this.finish(Feed::Stop)
    }

    fn cancel(self: Box<Self>) {
        let mut this = *self;
        let _ = this.finish(Feed::Cancel);
    }
}

impl Drop for CpalRecording {
    fn drop(&mut self) {
        // The input callback holds a sender too, so the thread would wait forever for a
        // disconnect: ask it to stop. After `stop` or `cancel` the thread is gone and this
        // send does nothing.
        let _ = self.feed.send(Feed::Cancel);
    }
}

/// Body of the recording thread. Errors before the stream runs are sent through `ready`; the
/// value returned here is then never read.
fn record_thread(
    device: Option<String>,
    feed: Sender<Feed>,
    commands: Receiver<Feed>,
    ready: Sender<Result<(), AudioError>>,
    status: Arc<Mutex<RecordingStatus>>,
) -> Result<VoiceClip, AudioError> {
    let (stream, encoder) = match open_input(device.as_deref(), feed) {
        Ok(opened) => opened,
        Err(err) => {
            let _ = ready.send(Err(err));
            return Err(AudioError::Empty);
        }
    };
    if let Err(err) = stream.play().map_err(device_error) {
        let _ = ready.send(Err(err));
        return Err(AudioError::Empty);
    }
    let _ = ready.send(Ok(()));
    let outcome = run_recording(&commands, encoder, &status);
    drop(stream);
    outcome
}

/// Encodes the samples the callback sends, until told to stop or cancel.
fn run_recording(
    commands: &Receiver<Feed>,
    mut encoder: VoiceEncoder,
    status: &Mutex<RecordingStatus>,
) -> Result<VoiceClip, AudioError> {
    loop {
        match commands.recv() {
            Ok(Feed::Samples(chunk)) => {
                encoder.push(&chunk);
                *lock(status) = recording_status(&encoder);
            }
            Ok(Feed::Stop) => return encoder.finish(),
            Ok(Feed::Cancel) | Err(_) => return Err(AudioError::Empty),
        }
    }
}

/// Opens the microphone: the stream (not started yet) and the encoder for its samples.
fn open_input(
    device: Option<&str>,
    feed: Sender<Feed>,
) -> Result<(cpal::Stream, VoiceEncoder), AudioError> {
    let host = cpal::default_host();
    let device = find_device(&host, device, Side::Input)?;
    let config = device.default_input_config().map_err(device_error)?;
    let stream = input_stream(&device, &config, feed)?;
    let encoder = VoiceEncoder::new(config.sample_rate(), config.channels())?;
    Ok((stream, encoder))
}

/// Builds the input stream in the device's own sample format, converted to `f32`.
fn input_stream(
    device: &Device,
    config: &SupportedStreamConfig,
    feed: Sender<Feed>,
) -> Result<cpal::Stream, AudioError> {
    let stream_config = config.config();
    match config.sample_format() {
        SampleFormat::F32 => build_input::<f32>(device, stream_config, feed, |s| s),
        SampleFormat::I16 => {
            build_input::<i16>(device, stream_config, feed, |s| f32::from(s) / 32768.0)
        }
        SampleFormat::U16 => build_input::<u16>(device, stream_config, feed, |s| {
            (f32::from(s) - 32768.0) / 32768.0
        }),
        other => Err(unsupported_format(other)),
    }
}

/// Input stream of samples `T`. Each callback sends one chunk to the recording thread.
fn build_input<T: SizedSample + 'static>(
    device: &Device,
    config: StreamConfig,
    feed: Sender<Feed>,
    convert: fn(T) -> f32,
) -> Result<cpal::Stream, AudioError> {
    device
        .build_input_stream::<T, _, _>(
            config,
            move |data: &[T], _| {
                let chunk: Vec<f32> = data.iter().map(|&sample| convert(sample)).collect();
                // A closed channel means the recording is over: the chunk is dropped.
                let _ = feed.send(Feed::Samples(chunk));
            },
            report_stream_error,
            None,
        )
        .map_err(device_error)
}

impl Player for CpalPlayer {
    fn play(&self, pcm: Pcm, device: Option<&str>) -> Result<Box<dyn Playback>, AudioError> {
        let device = device.map(str::to_owned);
        let (stop_tx, stop_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let handle = std::thread::Builder::new()
            .name("audio-play".to_owned())
            .spawn(move || play_thread(device, pcm, ready_tx, stop_rx))
            .map_err(thread_error)?;
        let cursor = await_ready(ready_rx)?;
        Ok(Box::new(CpalPlayback {
            cursor,
            stop: stop_tx,
            handle,
        }))
    }
}

/// A playback on its own thread. The thread holds the stream until the playback is stopped or
/// dropped.
struct CpalPlayback {
    cursor: Arc<Cursor>,
    stop: Sender<()>,
    handle: JoinHandle<()>,
}

impl Playback for CpalPlayback {
    fn status(&self) -> PlaybackStatus {
        self.cursor.status()
    }

    fn pause(&self) {
        self.cursor.pause();
    }

    fn resume(&self) {
        self.cursor.resume();
    }

    fn seek(&self, to: Duration) {
        self.cursor.seek(to);
    }

    fn set_speed(&self, speed: f32) {
        self.cursor.set_speed(speed);
    }

    fn stop(self: Box<Self>) {
        let this = *self;
        let _ = this.stop.send(());
        let _ = this.handle.join();
    }
}

/// Body of the playback thread. Errors before the stream runs are sent through `ready`.
fn play_thread(
    device: Option<String>,
    pcm: Pcm,
    ready: Sender<Result<Arc<Cursor>, AudioError>>,
    stop: Receiver<()>,
) {
    let (stream, cursor) = match open_output(device.as_deref(), pcm) {
        Ok(opened) => opened,
        Err(err) => {
            let _ = ready.send(Err(err));
            return;
        }
    };
    if let Err(err) = stream.play().map_err(device_error) {
        let _ = ready.send(Err(err));
        return;
    }
    let _ = ready.send(Ok(cursor));
    // Holds the stream until the playback stops or is dropped (then the channel disconnects).
    let _ = stop.recv();
}

/// Opens the speaker: the stream (not started yet) and the cursor it reads. The samples are
/// resampled to the device rate here, once.
fn open_output(device: Option<&str>, pcm: Pcm) -> Result<(cpal::Stream, Arc<Cursor>), AudioError> {
    if pcm.sample_rate == 0 {
        return Err(AudioError::Format(
            "sample rate must not be zero".to_owned(),
        ));
    }
    let host = cpal::default_host();
    let device = find_device(&host, device, Side::Output)?;
    let config = device.default_output_config().map_err(device_error)?;
    let rate = config.sample_rate();
    let samples = resample_linear(&pcm.samples, pcm.sample_rate, rate);
    let cursor = Arc::new(Cursor::new(samples.into(), rate));
    let stream = output_stream(&device, &config, Arc::clone(&cursor))?;
    Ok((stream, cursor))
}

/// Builds the output stream in the device's sample format. `f32` is written as is; `i16` and
/// `u16` are converted from the cursor's `f32` samples.
fn output_stream(
    device: &Device,
    config: &SupportedStreamConfig,
    cursor: Arc<Cursor>,
) -> Result<cpal::Stream, AudioError> {
    let stream_config = config.config();
    match config.sample_format() {
        SampleFormat::F32 => build_output::<f32>(device, stream_config, cursor, |s| s),
        SampleFormat::I16 => build_output::<i16>(device, stream_config, cursor, to_i16),
        SampleFormat::U16 => build_output::<u16>(device, stream_config, cursor, to_u16),
        other => Err(unsupported_format(other)),
    }
}

/// Output stream of samples `T`, filled from the cursor on each callback. The engine and
/// its buffers are built here, once; the callback only writes into a fixed stack scratch.
fn build_output<T: SizedSample + 'static>(
    device: &Device,
    config: StreamConfig,
    cursor: Arc<Cursor>,
    convert: fn(f32) -> T,
) -> Result<cpal::Stream, AudioError> {
    let channels = usize::from(config.channels).max(1);
    let mut engine = PlaybackEngine::new(cursor);
    device
        .build_output_stream::<T, _, _>(
            config,
            move |out: &mut [T], _| {
                let mut mono = [0.0_f32; 1024];
                let mut done = 0;
                while done < out.len() {
                    let frames = ((out.len() - done) / channels).min(mono.len());
                    if frames == 0 {
                        break;
                    }
                    engine.fill_mono(&mut mono[..frames]);
                    for (i, &value) in mono[..frames].iter().enumerate() {
                        let converted = convert(value);
                        let base = done + i * channels;
                        for channel in 0..channels {
                            out[base + channel] = converted;
                        }
                    }
                    done += frames * channels;
                }
                if done < out.len() {
                    // A trailing partial frame cannot happen with a valid device config.
                    out[done..].fill(convert(0.0));
                }
            },
            report_stream_error,
            None,
        )
        .map_err(device_error)
}

/// Float to the signed 16-bit range, clamped.
fn to_i16(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * 32767.0) as i16
}

/// Float to the unsigned 16-bit range (centred on 32768), clamped.
fn to_u16(sample: f32) -> u16 {
    ((sample.clamp(-1.0, 1.0) * 32767.0) as i32 + 32768) as u16
}

/// Which kind of device to look for.
#[derive(Clone, Copy)]
enum Side {
    Input,
    Output,
}

impl Side {
    fn name(self) -> &'static str {
        match self {
            Side::Input => "input",
            Side::Output => "output",
        }
    }
}

/// The device to use: the one whose id text equals `wanted` (the `Display` of its `DeviceId`),
/// else the host default. An unknown id falls back to the default. Neither the id nor the name
/// is logged.
fn find_device(host: &Host, wanted: Option<&str>, side: Side) -> Result<Device, AudioError> {
    if let Some(wanted) = wanted.filter(|id| !id.is_empty()) {
        let devices: Vec<Device> = match side {
            Side::Input => host.input_devices().map(|found| found.collect::<Vec<_>>()),
            Side::Output => host.output_devices().map(|found| found.collect::<Vec<_>>()),
        }
        .map_err(device_error)?;
        if let Some(device) = devices
            .into_iter()
            .find(|device| device.id().is_ok_and(|id| id.to_string() == wanted))
        {
            return Ok(device);
        }
        tracing::info!("selected audio device missing, using the default");
    }
    let default = match side {
        Side::Input => host.default_input_device(),
        Side::Output => host.default_output_device(),
    };
    default.ok_or_else(|| AudioError::Device(format!("no {} device", side.name())))
}

/// Waits for a thread to report that its stream runs (or why not).
fn await_ready<T>(ready: Receiver<Result<T, AudioError>>) -> Result<T, AudioError> {
    ready.recv().unwrap_or_else(|_| {
        Err(AudioError::Codec(
            "audio thread stopped before it started".to_owned(),
        ))
    })
}

/// Logs a stream error. Only the error kind is logged, never the device or the audio.
fn report_stream_error(err: cpal::Error) {
    tracing::warn!(error = %err, "audio stream error");
}

fn device_error(err: cpal::Error) -> AudioError {
    AudioError::Device(err.to_string())
}

fn thread_error(err: std::io::Error) -> AudioError {
    AudioError::Codec(format!("audio thread: {err}"))
}

fn unsupported_format(format: SampleFormat) -> AudioError {
    AudioError::Device(format!("unsupported sample format {format:?}"))
}

/// Locks a mutex, ignoring poisoning: the state is plain data, always valid.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
