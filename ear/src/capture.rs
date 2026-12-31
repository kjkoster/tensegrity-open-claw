//! The ear's capture: an input through cpal, the system's default or one named, cut into mono
//! blocks for the pipeline on the ear's own thread.
//!
//! cpal calls back on the system's audio thread with buffers of whatever size it likes. That
//! thread must never wait, so the callback only mixes the channels listened to to mono and
//! queues them; the ear's thread cuts the queue into fixed blocks and runs the pipeline on
//! them. The thread never dies: a failed, stalled or lost input is logged and reopened with backoff, and the
//! listener sees stale snapshots in the meantime.

use crate::config as cfg;
use crate::pipeline::FeaturePipeline;
use crate::{AudioFeatures, Heard, Input};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, InputCallbackInfo, SampleFormat, SizedSample, StreamConfig};
use std::convert::Infallible;
use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError};
use std::thread;
use std::time::{Duration, Instant};

type Failure = Box<dyn Error + Send + Sync>;

/// Spawns the capture on its own thread and returns at once.
pub(crate) fn spawn(heard: Heard, input: Input) {
    thread::Builder::new()
        .name("ear".into())
        .spawn(move || {
            let mut backoff_s = 1u64;
            loop {
                let opened = Instant::now();
                let Err(e) = listen(&heard, &input);
                eprintln!("ear: {e}");
                if opened.elapsed().as_secs() > 60 {
                    backoff_s = 1;
                }
                eprintln!("ear: reopening the input in {backoff_s}s");
                thread::sleep(Duration::from_secs(backoff_s));
                backoff_s = (backoff_s * 2).min(cfg::DEVICE_RETRY_MAX_S);
            }
        })
        .expect("ear: cannot start its thread");
}

/// Opens the input and runs the pipeline on it until it fails, and says why.
fn listen(heard: &Heard, input: &Input) -> Result<Infallible, Failure> {
    let host = cpal::default_host();
    let device = match input {
        Input::Default => host.default_input_device().ok_or("the system has no default input")?,
        Input::Named { name, .. } => host
            .input_devices()?
            .find(|device| device.to_string().contains(*name))
            .ok_or_else(|| format!("no input device named like {name:?}"))?,
    };
    let supported = device.default_input_config()?;
    let format = supported.sample_format();
    let config: StreamConfig = supported.config();
    let channels = usize::from(config.channels);
    if channels == 0 {
        return Err(format!("{device} reports no channels").into());
    }
    let heard_channels = match input {
        Input::Default => 0..channels,
        Input::Named { channels: wanted, .. } => wanted.clone(),
    };
    if heard_channels.is_empty() || heard_channels.end > channels {
        return Err(format!("{device} has {channels} channel(s), not channels {heard_channels:?}").into());
    }
    eprintln!(
        "ear: listening to {device}: {} Hz, channel(s) {}–{} of {channels}, {format}",
        config.sample_rate,
        heard_channels.start + 1,
        heard_channels.end,
    );

    let (samples, queue) = mpsc::sync_channel::<Vec<f32>>(cfg::QUEUED_BUFFERS);
    // The buffers the callback fills, allocated here, not on the audio thread, and handed back
    // to it once the ear's thread has read them.
    let (emptied, empty) = mpsc::sync_channel::<Vec<f32>>(cfg::QUEUED_BUFFERS);
    for _ in 0..cfg::QUEUED_BUFFERS {
        emptied
            .try_send(Vec::with_capacity(cfg::QUEUED_BUFFER_FRAMES))
            .expect("ear: the channel of empty buffers has room for every buffer");
    }
    let (failures, failed) = mpsc::channel::<cpal::Error>();
    let dropped = Arc::new(AtomicU64::new(0));
    let layout = (channels, heard_channels);
    let queues = (samples, empty);
    let stream = match format {
        SampleFormat::F32 => open::<f32>(&device, &config, layout, queues, failures, &dropped),
        SampleFormat::I16 => open::<i16>(&device, &config, layout, queues, failures, &dropped),
        SampleFormat::I32 => open::<i32>(&device, &config, layout, queues, failures, &dropped),
        SampleFormat::U16 => open::<u16>(&device, &config, layout, queues, failures, &dropped),
        other => return Err(format!("{device} delivers {other}, which the ear does not read").into()),
    }?;
    stream.play()?;

    run(heard, config.sample_rate as f32, (&queue, &emptied), &failed, &dropped)
}

/// Builds the input stream, of `layout`'s channels a frame, of which it hears those in its
/// range. The callback runs on the system's audio thread, where nothing may block, allocate
/// or print: it mixes those channels to mono into an empty buffer and queues it, counting what
/// found no empty buffer, and the ear's thread reports that count.
fn open<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    (channels, heard): (usize, std::ops::Range<usize>),
    (samples, empty): (SyncSender<Vec<f32>>, Receiver<Vec<f32>>),
    failures: mpsc::Sender<cpal::Error>,
    dropped: &Arc<AtomicU64>,
) -> Result<cpal::Stream, Failure>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let dropped = Arc::clone(dropped);
    let misshapen = failures.clone();
    let on_data = move |data: &[T], _: &InputCallbackInfo| {
        if !data.len().is_multiple_of(channels) {
            let e = format!("a buffer of {} samples is not whole {channels}-channel frames", data.len());
            if misshapen.send(cpal::Error::with_message(ErrorKind::InvalidInput, e)).is_err() {
                // The ear's thread let go of the channel: it is reopening, and drops this
                // stream with it.
            }
        }
        // Every buffer is queued or being read: the ear's thread has fallen behind. Gone, the
        // ear's thread let go of it: it is reopening, and drops this stream.
        let mut mono = match empty.try_recv() {
            Ok(mono) => mono,
            Err(TryRecvError::Empty) => {
                dropped.fetch_add(1, Ordering::Relaxed);
                return;
            }
            Err(TryRecvError::Disconnected) => return,
        };
        let heard_count = heard.len() as f32;
        mono.clear();
        mono.extend(
            data.chunks_exact(channels)
                .map(|frame| frame[heard.clone()].iter().map(|s| s.to_sample::<f32>()).sum::<f32>() / heard_count),
        );
        match samples.try_send(mono) {
            Ok(()) => {}
            // Never, as there are no more buffers than the queue has room for.
            Err(TrySendError::Full(_)) => {
                dropped.fetch_add(1, Ordering::Relaxed);
            }
            // The ear's thread let go of the queue: it is reopening, and drops this stream.
            Err(TrySendError::Disconnected(_)) => {}
        }
    };
    let on_error = move |e: cpal::Error| {
        // An unbounded channel, so the error is never lost to a full queue. If the ear's
        // thread has already let go, it is reopening; the error is said here instead.
        if let Err(unsent) = failures.send(e) {
            eprintln!("ear: the input failed while being reopened: {}", unsent.0);
        }
    };
    Ok(device.build_input_stream::<T, _, _>(*config, on_data, on_error, None)?)
}

/// Cuts the queued input into blocks and publishes each block's features, handing each buffer
/// back emptied, until the input fails, stalls or stops.
fn run(
    heard: &Heard,
    rate: f32,
    (queue, emptied): (&Receiver<Vec<f32>>, &SyncSender<Vec<f32>>),
    failed: &Receiver<cpal::Error>,
    dropped: &AtomicU64,
) -> Result<Infallible, Failure> {
    let mut pipeline = FeaturePipeline::new(rate);
    let mut block = Vec::with_capacity(cfg::BLOCK_FRAMES);
    let mut reported_dropped = 0;
    let mut zeros_s = 0.0f32;
    let mut warned_zeros = false;
    let mut last_status = Instant::now();
    loop {
        while let Ok(e) = failed.try_recv() {
            match e.kind() {
                // The stream carries on through these: a glitch, a reroute to the new default
                // input, or real-time priority refused.
                ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied => {
                    eprintln!("ear: {e}");
                }
                _ => return Err(format!("the input failed: {e}").into()),
            }
        }
        let buffer = match queue.recv_timeout(cfg::STALL) {
            Ok(buffer) => buffer,
            Err(RecvTimeoutError::Timeout) => {
                return Err(format!("the input delivered nothing for {:?}", cfg::STALL).into());
            }
            Err(RecvTimeoutError::Disconnected) => return Err("the input stopped".into()),
        };

        let now_dropped = dropped.load(Ordering::Relaxed);
        if now_dropped != reported_dropped {
            eprintln!("ear: fell behind; {} input buffer(s) dropped", now_dropped - reported_dropped);
            reported_dropped = now_dropped;
        }

        for &sample in &buffer {
            block.push(sample);
            if block.len() < cfg::BLOCK_FRAMES {
                continue;
            }
            // Exact zeros for seconds on end is no room, however quiet: on macOS it is what a
            // program gets without microphone permission.
            if block.iter().all(|&s| s == 0.0) {
                zeros_s += cfg::BLOCK_FRAMES as f32 / rate;
                if zeros_s >= cfg::DIGITAL_SILENCE_S && !warned_zeros {
                    eprintln!(
                        "ear: WARNING — the input has been exact zeros for {zeros_s:.0}s: no \
                         microphone permission, a muted input, or the wrong device"
                    );
                    warned_zeros = true;
                }
            } else {
                if warned_zeros {
                    eprintln!("ear: the input hears something again");
                }
                zeros_s = 0.0;
                warned_zeros = false;
            }

            let features = pipeline.process_block(&block);
            heard.publish(features);
            block.clear();

            if last_status.elapsed().as_secs_f32() >= cfg::STATUS_INTERVAL_S {
                last_status = Instant::now();
                status(&features);
            }
        }
        match emptied.try_send(buffer) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                panic!("ear: more buffers handed back than were handed out");
            }
            Err(TrySendError::Disconnected(_)) => return Err("the input stopped taking buffers".into()),
        }
    }
}

fn status(features: &AudioFeatures) {
    eprintln!(
        "ear: status {} music={:.2} energy={:.2} lately={:.2} floor={:.4} agc_ref={:.4} \
         onsets={} onset_rate={:.1}/s tone={:+.2} bpm={:.1} sure={:.2} beats={} sections={}",
        if features.music { "MUSIC" } else { "SILENCE" },
        features.music_amount,
        features.energy,
        features.loudness_lately,
        features.noise_floor,
        features.agc_ref,
        features.onset_count,
        features.onset_rate,
        features.tone,
        features.bpm,
        features.tempo_confidence,
        features.beat_count,
        features.section_count,
    );
}
