//! A video played by `ffmpeg` into raw RGBA frames, for a view that uploads them as a texture.
//!
//! One process per feed: `ffmpeg` loops the file in real time, the worker thread reads whole
//! frames and hands them on; a slow reader lets the pipe push back instead of piling frames up.
//! Linux only: elsewhere there is no feed and the caller draws its fallback.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};

/// The frames the overlay plays per second.
pub const FPS: u32 = 25;

/// One running video, its frames and their size.
pub struct VideoFeed {
    child: Child,
    frames: Receiver<Vec<u8>>,
    size: (usize, usize),
    path: PathBuf,
}

impl VideoFeed {
    /// Opens `path` as a muted, looping video `width` pixels wide, its height following the
    /// picture. `None` when the file is missing, `ffmpeg`/`ffprobe` cannot run, or the picture
    /// cannot be read.
    pub fn open(path: impl AsRef<Path>, width: u32) -> Option<Self> {
        let path = path.as_ref().to_path_buf();
        if !path.is_file() || width == 0 {
            return None;
        }
        let (source_width, source_height) = probe(&path)?;
        if source_width == 0 || source_height == 0 {
            return None;
        }
        let mut height =
            ((width as f64 * source_height as f64 / source_width as f64).round()) as usize;
        height -= height % 2;
        if height == 0 {
            return None;
        }

        let mut child = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-stream_loop",
                "-1",
                "-re",
                "-i",
            ])
            .arg(&path)
            .args([
                "-an",
                "-vf",
                &format!("scale={width}:{height}"),
                "-r",
                &FPS.to_string(),
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut stdout = child.stdout.take()?;

        let (sender, receiver) = sync_channel::<Vec<u8>>(2);
        let frame_bytes = width as usize * height * 4;
        std::thread::spawn(move || {
            let mut buffer = vec![0u8; frame_bytes];
            loop {
                if stdout.read_exact(&mut buffer).is_err() {
                    break;
                }
                if sender.send(buffer.clone()).is_err() {
                    break;
                }
            }
        });

        Some(Self {
            child,
            frames: receiver,
            size: (width as usize, height),
            path,
        })
    }

    /// The newest frame, if one arrived since the last call.
    pub fn poll(&mut self) -> Option<Vec<u8>> {
        match self.frames.try_recv() {
            Ok(frame) => Some(frame),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => None,
        }
    }

    /// The frame size in pixels: width and height.
    pub fn size(&self) -> (usize, usize) {
        self.size
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for VideoFeed {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A video's own width and height, through `ffprobe`.
fn probe(path: &Path) -> Option<(u32, u32)> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut parts = text.trim().split(',');
    let width = parts.next()?.trim().parse().ok()?;
    let height = parts.next()?.trim().parse().ok()?;
    Some((width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_has_no_feed() {
        assert!(VideoFeed::open("/nonexistent/overlay.mp4", 320).is_none());
    }
}
