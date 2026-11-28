//! The camera and the screen of a drive instance: test patterns, so calls and the video path get
//! frames without hardware. A moving gradient, 640x360 at 15 fps, the same for both.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use lattice_core::api::calls::{ScreenSourceInfo, ScreenSourceKind};
use lattice_core::ports::{
    CameraCapture, CameraSource, PortError, RgbaFrame, ScreenCapture, ScreenSource,
};
use tokio::sync::mpsc;

const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;
const FPS: u64 = 15;

/// Stops the generator thread of a capture when the capture is dropped.
struct Stop(Arc<AtomicBool>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Frame `tick` of the pattern: red ramps across and moves, green ramps down, blue ramps with time.
fn frame(tick: u64) -> RgbaFrame {
    let shift = (tick * 4 % 256) as u32;
    let blue = (tick * 2 % 256) as u8;
    let mut data = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
    for y in 0..HEIGHT {
        let green = (y * 255 / HEIGHT) as u8;
        for x in 0..WIDTH {
            let red = ((x * 255 / WIDTH + shift) % 256) as u8;
            data.extend_from_slice(&[red, green, blue, 255]);
        }
    }
    RgbaFrame {
        width: WIDTH,
        height: HEIGHT,
        data,
    }
}

/// Starts a thread that sends a frame every 1/FPS s until the capture is dropped or the channel
/// closes. A full channel drops the frame, as the ports ask.
fn start_pattern(frames: mpsc::Sender<RgbaFrame>) -> CameraCapture {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    std::thread::spawn(move || {
        let period = Duration::from_millis(1000 / FPS);
        let mut tick = 0;
        while !flag.load(Ordering::SeqCst) && !frames.is_closed() {
            let _ = frames.try_send(frame(tick));
            tick += 1;
            std::thread::sleep(period);
        }
    });
    CameraCapture(Box::new(Stop(stop)))
}

/// The test-pattern camera of a drive instance.
pub struct Camera;

impl CameraSource for Camera {
    fn start(
        &self,
        _device: Option<&str>,
        frames: mpsc::Sender<RgbaFrame>,
    ) -> Result<CameraCapture, PortError> {
        Ok(start_pattern(frames))
    }

    fn devices(&self) -> Vec<(String, String)> {
        vec![("pattern".to_owned(), "Test pattern".to_owned())]
    }
}

/// The test-pattern screen of a drive instance.
pub struct Screen;

impl ScreenSource for Screen {
    fn sources(&self) -> Vec<ScreenSourceInfo> {
        vec![ScreenSourceInfo {
            id: "pattern:1".to_owned(),
            name: "Test pattern".to_owned(),
            kind: ScreenSourceKind::Monitor,
        }]
    }

    fn start(
        &self,
        _source: &str,
        frames: mpsc::Sender<RgbaFrame>,
    ) -> Result<ScreenCapture, PortError> {
        Ok(start_pattern(frames))
    }
}
