// SPDX-License-Identifier: GPL-3.0-or-later
//! Sound cards without a server in between, through the audio library.
//!
//! Each side is a stream of its own. A stream belongs to a thread that opens
//! it, waits, and closes it, since the library may never come back from closing
//! the stream of a device that was pulled out. Nobody waits longer than a
//! moment for that thread.
//!
//! The library tells of at most 32 channels, however many there are, so the
//! system is asked for the real number.
use crate::lang::say;
use super::{
    joint::{
        deck::{Hears, Speaks},
        Card, Cards, Wish, Work,
    },
    rig::{Home, Intake, Open, Outlet, Parts, Shape, System, To, CHUNK},
    *,
};
use std::ffi::{c_char, c_int, c_uint, c_void, CString};

/// Devices that take any number of channels are not sound cards but shared
/// outputs. Those get two unless the user wants more.
const ANY: usize = 32;
/// How long to wait for a stream to open, and to close.
const OPENING: Duration = Duration::from_secs(5);
const CLOSING: Duration = Duration::from_secs(1);

// The library that `cpal` plays through is linked already.
extern "C" {
    fn snd_pcm_open(pcm: *mut *mut c_void, name: *const c_char, way: c_int, mode: c_int) -> c_int;
    fn snd_pcm_close(pcm: *mut c_void) -> c_int;
    fn snd_pcm_hw_params_malloc(params: *mut *mut c_void) -> c_int;
    fn snd_pcm_hw_params_free(params: *mut c_void);
    fn snd_pcm_hw_params_any(pcm: *mut c_void, params: *mut c_void) -> c_int;
    fn snd_pcm_hw_params_get_channels_min(params: *const c_void, n: *mut c_uint) -> c_int;
    fn snd_pcm_hw_params_get_channels_max(params: *const c_void, n: *mut c_uint) -> c_int;
}
/// The fewest and the most channels of a device, as the system tells.
fn range(name: &str, input: bool) -> Option<(usize, usize)> {
    const NONBLOCK: c_int = 1;
    let name = CString::new(name).ok()?;
    let (mut pcm, mut params) = (std::ptr::null_mut(), std::ptr::null_mut());
    let (mut min, mut max) = (0, 0);
    // SAFETY: every pointer is to a live value, and what is made here is freed
    // here. The handles are only used after the calls that make them succeed.
    unsafe {
        if snd_pcm_open(&mut pcm, name.as_ptr(), input.into(), NONBLOCK) < 0 {
            return None;
        }
        let mut good = snd_pcm_hw_params_malloc(&mut params) == 0;
        if good {
            good = snd_pcm_hw_params_any(pcm, params) >= 0
                && snd_pcm_hw_params_get_channels_min(params, &mut min) >= 0
                && snd_pcm_hw_params_get_channels_max(params, &mut max) >= 0;
            snd_pcm_hw_params_free(params);
        }
        snd_pcm_close(pcm);
        good.then_some((min as usize, max as usize))
    }
}
/// How many channels to open, of a device that has between so many.
fn wanted((min, max): (usize, usize), chosen: usize) -> usize {
    match chosen {
        0 if min <= 1 && max >= ANY => 2,
        0 => max,
        n => n.clamp(min.max(1), max.max(1)),
    }
    .min(ports::MOST)
}
fn chosen(input: bool, config: &AudioConfig) -> usize {
    (if input { config.ins } else { config.outs }) as usize
}
fn device_name(input: bool, config: &AudioConfig) -> &str {
    let name = if input { &config.input } else { &config.output };
    name.as_deref().unwrap_or("default")
}
/// How many channels a device would be opened with.
pub fn count(input: bool, config: &AudioConfig) -> Result<usize> {
    if let Some(all) = range(device_name(input, config), input) {
        return Ok(wanted(all, chosen(input, config)));
    }
    let (_, options) = find_any(input, config)?;
    let all = options.iter().map(|r| r.channels() as usize);
    let all = (all.clone().min().unwrap_or(0), all.max().unwrap_or(0));
    Ok(wanted(all, chosen(input, config)))
}

struct Plan {
    device: Device,
    config: StreamConfig,
    format: SampleFormat,
}
/// Ways to open one side, the best first.
fn plans(input: bool, config: &AudioConfig) -> Result<Vec<Plan>> {
    // Asked before the library has the device, which may let in only one.
    let all = range(device_name(input, config), input);
    let (device, options) = find_any(input, config)?;
    let known = options.iter().map(|r| r.channels() as usize);
    let known = (known.clone().min().unwrap_or(0), known.max().unwrap_or(0));
    ensure!(known.1 > 0, "The device has no usable channels");
    let want = wanted(all.unwrap_or(known), chosen(input, config));
    let mut counts = vec![want];
    // What the library has seen is certain.
    let safe = options.iter().map(|r| r.channels() as usize);
    counts.extend(safe.clone().filter(|c| *c <= want).max());
    counts.extend(safe.filter(|c| *c >= want).min());
    counts.push(2);
    let mut plans: Vec<Plan> = vec![];
    for count in counts {
        // More than it tells of come with the same rates and formats.
        let near = count.min(known.1);
        let fit = options.iter().filter(|r| r.channels() as usize == near);
        let fit: Vec<_> = fit.cloned().collect();
        let done = plans.iter().any(|p| p.config.channels as usize == count);
        if fit.is_empty() || done {
            continue;
        }
        let (rate, option) = negotiate(input, &fit, (config.rate, config.near))?;
        let (mut stream, format) = settle(option, rate, config);
        stream.channels = count as u16;
        plans.push(Plan {
            device: device.clone(),
            config: stream,
            format,
        });
    }
    ensure!(!plans.is_empty(), "The device has no usable channels");
    Ok(plans)
}

/// A stream on a thread of its own, closed when this is dropped.
struct Keeper {
    stop: Option<mpsc::Sender<()>>,
    done: mpsc::Receiver<()>,
    /// Off once nobody cares about the stream any more.
    live: Arc<AtomicBool>,
}
/// Notices an input from which nothing comes any more. After a program was too
/// late for it once, the library waits for the card to go on, which it does not
/// do by itself, and says nothing.
struct Guard {
    /// Blocks that have come.
    came: Arc<AtomicU64>,
    /// Without any for so long, more was missed than the card can keep.
    rest: Duration,
    tell: Box<dyn Fn() + Send>,
}
impl Guard {
    fn new(plan: &Plan, tell: impl Fn() + Send + 'static) -> Self {
        // The buffer of the card has four blocks.
        let long = shape(plan).block as f64 * 8. / plan.config.sample_rate.0 as f64;
        Self {
            came: Default::default(),
            rest: Duration::from_secs_f64(long).max(Duration::from_millis(60)),
            tell: Box::new(tell),
        }
    }
    /// Look until the stream is to be closed.
    fn watch(&self, wait: &mpsc::Receiver<()>) {
        let mut seen = 0;
        while let Err(mpsc::RecvTimeoutError::Timeout) = wait.recv_timeout(self.rest) {
            let came = self.came.load(Relaxed);
            if came > 0 && came == seen {
                (self.tell)();
            }
            seen = came;
        }
    }
}
impl Keeper {
    /// Run `make` on a new thread and keep what it makes there.
    fn new(
        live: Arc<AtomicBool>,
        guard: Option<Guard>,
        make: impl FnOnce() -> Result<Stream> + Send + 'static,
    ) -> Result<Self> {
        let (stop, wait) = mpsc::channel::<()>();
        let (tell, done) = mpsc::channel();
        let (say, opened) = mpsc::channel();
        thread::Builder::new()
            .name("audio-stream".into())
            .spawn(move || {
                let made = make().and_then(|s| {
                    s.play()?;
                    Ok(s)
                });
                let stream = match made {
                    Ok(stream) => {
                        let _ = say.send(Ok(()));
                        stream
                    }
                    Err(e) => {
                        let _ = say.send(Err(e));
                        return;
                    }
                };
                // Ends when the other side is dropped.
                match guard {
                    Some(guard) => guard.watch(&wait),
                    None => drop(wait.recv()),
                }
                drop(stream);
                let _ = tell.send(());
            })?;
        match opened.recv_timeout(OPENING) {
            Ok(done) => done?,
            Err(_) => bail!("The audio device does not answer"),
        }
        Ok(Self {
            stop: Some(stop),
            done,
            live,
        })
    }
}
impl Drop for Keeper {
    fn drop(&mut self) {
        self.live.store(false, Relaxed);
        self.stop = None;
        let _ = self.done.recv_timeout(CLOSING);
    }
}

/// Tell that a stream has stopped. The library calls this over and over then,
/// so it takes a rest each time.
fn trouble(live: Arc<AtomicBool>, tell: impl Fn() + Send + 'static) -> Error {
    Box::new(move |_| {
        if live.load(Relaxed) {
            tell();
        }
        thread::sleep(Duration::from_millis(5));
    })
}
type Error = Box<dyn FnMut(cpal::StreamError) + Send>;

/// Whoever fills an output. `late` is how many frames it takes until the first
/// one is heard.
trait Pour: Send + 'static {
    fn pour(&mut self, out: &mut [f32], late: Option<u32>);
}
/// Whoever hears an input. `late` is how many frames before the end of the block
/// its last one was heard.
trait Drink: Send + 'static {
    fn drink(&mut self, data: &[f32], late: Option<u64>);
}
/// A half of the rig, on a device of its own.
struct Alone<T>(Home<T>, Arc<rig::Health>);
impl Pour for Alone<Outlet> {
    fn pour(&mut self, out: &mut [f32], late: Option<u32>) {
        if let Some(late) = late {
            self.1.late_out.store(late, Relaxed);
        }
        self.0.fill(out);
    }
}
impl Drink for Alone<Intake> {
    fn drink(&mut self, data: &[f32], late: Option<u64>) {
        self.0.take(data, late);
    }
}
/// One card of a set.
impl Pour for Speaks {
    fn pour(&mut self, out: &mut [f32], late: Option<u32>) {
        self.fill(out, late.unwrap_or(0).into(), joint::now());
    }
}
impl Drink for Hears {
    fn drink(&mut self, data: &[f32], late: Option<u64>) {
        self.take(data, late.map(|l| l as f64), joint::now());
    }
}

fn play(plan: &Plan, half: impl Pour, error: Error) -> Result<Stream> {
    match plan.format {
        SampleFormat::F32 => play_as::<f32>(plan, half, error),
        SampleFormat::I16 => play_as::<i16>(plan, half, error),
        _ => play_as::<i32>(plan, half, error),
    }
}
fn play_as<T: SizedSample + FromSample<f32>>(
    plan: &Plan,
    mut half: impl Pour,
    error: Error,
) -> Result<Stream> {
    let rate = plan.config.sample_rate.0 as f64;
    let ch = plan.config.channels as usize;
    let mut room = vec![0f32; CHUNK * 8 * ch];
    Ok(plan.device.build_output_stream(
        &plan.config,
        move |data: &mut [T], info| {
            crate::audio::live::urgent::serves();
            let t = info.timestamp();
            let late = t.playback.duration_since(&t.callback);
            let late = late.map(|d| (d.as_secs_f64() * rate).round() as u32);
            let mut sent = 0;
            for part in data.chunks_mut(room.len()) {
                let room = &mut room[..part.len()];
                half.pour(room, late.map(|l| l + sent));
                sent += (part.len() / ch) as u32;
                for (y, x) in part.iter_mut().zip(room) {
                    *y = T::from_sample(*x);
                }
            }
        },
        error,
        None,
    )?)
}
fn hear(plan: &Plan, came: Arc<AtomicU64>, half: impl Drink, error: Error) -> Result<Stream> {
    match plan.format {
        SampleFormat::F32 => hear_as::<f32>(plan, came, half, error),
        SampleFormat::I16 => hear_as::<i16>(plan, came, half, error),
        _ => hear_as::<i32>(plan, came, half, error),
    }
}
fn hear_as<T: SizedSample>(
    plan: &Plan,
    came: Arc<AtomicU64>,
    mut half: impl Drink,
    error: Error,
) -> Result<Stream>
where
    f32: FromSample<T>,
{
    let rate = plan.config.sample_rate.0 as f64;
    let ch = plan.config.channels as usize;
    let mut room = vec![0f32; CHUNK * 8 * ch];
    Ok(plan.device.build_input_stream(
        &plan.config,
        move |data: &[T], info| {
            came.fetch_add(1, Relaxed);
            let t = info.timestamp();
            let late = t.callback.duration_since(&t.capture);
            let mut left = data.len() / ch;
            // What the block itself holds is not a delay.
            let late = late.map(|d| (d.as_secs_f64() * rate).round() as u64);
            let late = late.map(|l| l.saturating_sub(left as u64));
            for part in data.chunks(room.len()) {
                let room = &mut room[..part.len()];
                for (y, x) in room.iter_mut().zip(part) {
                    *y = f32::from_sample(*x);
                }
                left -= part.len() / ch;
                half.drink(room, late.filter(|_| left == 0));
            }
        },
        error,
        None,
    )?)
}

/// What a plan turns out to be.
fn shape(plan: &Plan) -> Shape {
    let rate = plan.config.sample_rate.0;
    Shape {
        channels: plan.config.channels as usize,
        rate,
        // The library asks for a quarter of the buffer at a time.
        block: match plan.config.buffer_size {
            cpal::BufferSize::Fixed(n) => n / 4,
            cpal::BufferSize::Default => rate / 40,
        },
    }
}

/// Single cards of a set, opened in the same way.
impl Cards for Direct {
    fn open(&mut self, wish: Wish, make: Box<dyn FnOnce(Shape) -> Work + Send>) -> Result<Card> {
        let input = wish.side == To::In;
        let name = (wish.device != "default").then(|| wish.device.to_string());
        let config = AudioConfig {
            input: name.clone(),
            output: name,
            ins: wish.channels as u16,
            outs: wish.channels as u16,
            rate: wish.rate,
            near: wish.near,
            buffer: wish.buffer,
            ..AudioConfig::default()
        };
        let plan = plans(input, &config)?.into_iter().next();
        let plan = plan.context("The device has no usable channels")?;
        let shape = shape(&plan);
        let live = Arc::new(AtomicBool::new(true));
        let broken = Arc::new(wish.broken);
        let tell = broken.clone();
        let guard = input.then(|| Guard::new(&plan, move || tell()));
        let came = guard.as_ref().map(|g| g.came.clone());
        let error = trouble(live.clone(), move || broken());
        let hold = Keeper::new(live, guard, move || match make(shape) {
            Work::Out(half) => play(&plan, half, error),
            Work::In(half) => hear(&plan, came.unwrap_or_default(), half, error),
        })?;
        Ok(Card {
            shape,
            _hold: Box::new(hold),
        })
    }
    fn there(&self, device: &str) -> Option<bool> {
        identity::there(device)
    }
}

pub struct Direct;
impl System for Direct {
    fn name(&self) -> String {
        say("the sound card").into()
    }
    fn duplex(&self) -> bool {
        false
    }
    fn open(&mut self, config: &AudioConfig, side: To, parts: &mut Parts) -> Result<Open> {
        let input = side == To::In;
        let mut last = None;
        for plan in plans(input, config)? {
            let shape = shape(&plan);
            let live = Arc::new(AtomicBool::new(true));
            let health = parts.health.clone();
            let tell = health.clone();
            let error = trouble(live.clone(), move || tell.stumble(side));
            let opened = if input {
                let half = Alone(parts.intake(shape.channels, shape.rate), health.clone());
                let guard = Guard::new(&plan, move || health.stumble(side));
                let came = guard.came.clone();
                Keeper::new(live, Some(guard), move || hear(&plan, came, half, error))
            } else {
                let rate = shape.rate;
                let bridge = Duration::from_secs_f64(shape.block as f64 * 4. / rate as f64);
                let half = parts.outlet(shape.channels, rate, shape.block, Some(bridge));
                let half = Alone(half, health);
                Keeper::new(live, None, move || play(&plan, half, error))
            };
            match opened {
                Ok(keeper) => {
                    return Ok(Open {
                        output: (!input).then_some(shape),
                        input: input.then_some(shape),
                        _hold: Box::new(keeper),
                    })
                }
                Err(e) => last = Some(e),
            }
        }
        Err(last.unwrap_or_else(|| anyhow!("No audio device")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_open_whole_and_shared_outputs_in_stereo() {
        assert_eq!(wanted((18, 18), 0), 18);
        assert_eq!(wanted((2, 64), 0), 64);
        assert_eq!(wanted((1, 128), 0), 2);
        assert_eq!(wanted((1, 128), 16), 16);
        assert_eq!(wanted((1, 1), 0), 1);
        assert_eq!(wanted((96, 96), 0), 64);
        assert_eq!(wanted((8, 8), 2), 8);
    }

    #[test]
    fn a_stream_that_never_closes_holds_nobody_up() {
        let keeper = Keeper::new(Default::default(), None, || bail!("No such device"));
        assert!(keeper.is_err());
        // The thread is still busy when nobody waits for it any more.
        let (stop, wait) = mpsc::channel::<()>();
        let (tell, done) = mpsc::channel();
        thread::spawn(move || {
            let _ = wait.recv();
            thread::sleep(CLOSING * 3);
            let _ = tell.send(());
        });
        let began = crate::audio::pace::Watch::start();
        drop(Keeper {
            stop: Some(stop),
            done,
            live: Default::default(),
        });
        assert!(began.elapsed() < CLOSING * 2);
    }
}
