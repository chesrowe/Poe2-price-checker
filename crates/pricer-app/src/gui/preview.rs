//! `poe2-pricer preview`: the overlay's own code prices an item text, opens
//! the panel at a fixed place, can show one listing's tooltip as if it were
//! hovered, saves the panel's own rendered frame as a PNG and quits. For
//! checking the panel without the game, the hotkey or a mouse.
//!
//! The picture is egui's rendered frame (`ViewportCommand::Screenshot`), not
//! a grab of the screen: it is right even when the display is asleep or
//! another window covers the panel, and what is not panel stays transparent.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use eframe::egui;

/// Give up when no answer has come by then.
const TIMEOUT: Duration = Duration::from_secs(60);
/// After the answer, let the window be sized, placed and drawn.
const SETTLE: Duration = Duration::from_millis(1000);
const SETTLE_FRAMES: u32 = 10;

/// What to show and where to save it.
#[derive(Debug, Clone)]
pub struct Preview {
    /// The item's text, as the game copies it.
    pub text: String,
    /// The PNG to write.
    pub out: PathBuf,
    /// Show this listing's tooltip (0 is the first row).
    pub hover_row: Option<usize>,
    /// Where the "cursor" is, in physical pixels: the panel opens beside it.
    pub at: (i32, i32),
    /// Press "Bulk offers" when poe.ninja prices the item, and wait for them.
    pub bulk: bool,
    /// Press Search when the item waits for it, and wait for the listings.
    pub search: bool,
    /// Show the first filler mod's tooltip, as if hovered.
    pub hover_filler: bool,
    /// Press "Live alert" on the trade search, then show the Live tab once
    /// listings come (a stand-in site only).
    pub live: bool,
    /// Show "Market at a glance" at this tab instead of pricing `text`.
    pub market: Option<usize>,
}

pub(super) struct State {
    job: Preview,
    started: Instant,
    ready_since: Option<Instant>,
    frames: u32,
    shot: Option<Receiver<Arc<egui::ColorImage>>>,
    done: bool,
}

impl State {
    pub fn new(job: Preview) -> Self {
        Self {
            job,
            started: Instant::now(),
            ready_since: None,
            frames: 0,
            shot: None,
            done: false,
        }
    }

    pub fn job(&self) -> &Preview {
        &self.job
    }

    /// Called each frame with whether the panel has its answer: once it has
    /// settled, asks egui for the frame, saves it, then closes the window.
    pub fn step(&mut self, ctx: &egui::Context, ready: bool) {
        if self.done {
            return;
        }
        ctx.request_repaint();
        if self.started.elapsed() > TIMEOUT {
            tracing::error!("preview: nothing to save within {TIMEOUT:?}");
            return self.finish(ctx);
        }
        if let Some(shot) = &self.shot {
            if let Ok(image) = shot.try_recv() {
                match self.save(&image) {
                    Ok(()) => println!("screenshot: {}", self.job.out.display()),
                    Err(e) => tracing::error!("preview: {e}"),
                }
                self.finish(ctx);
            }
            return;
        }
        if !ready {
            return;
        }
        let since = *self.ready_since.get_or_insert_with(Instant::now);
        self.frames += 1;
        if self.frames >= SETTLE_FRAMES && since.elapsed() >= SETTLE {
            let (tx, rx) = channel();
            let waker = ctx.clone();
            ctx.request_screenshot(move |image| {
                let _ = tx.send(image);
                waker.request_repaint();
            });
            self.shot = Some(rx);
        }
    }

    fn save(&self, image: &egui::ColorImage) -> Result<(), String> {
        let [width, height] = image.resolution();
        let rgba = image
            .pixels()
            .iter()
            .flat_map(|c| c.to_srgba_unmultiplied())
            .collect();
        let image = pricer_bundle::dds::Image {
            width: width as u32,
            height: height as u32,
            rgba,
        };
        let png = pricer_bundle::dds::to_png(&image).map_err(|e| e.to_string())?;
        std::fs::write(&self.job.out, png)
            .map_err(|e| format!("writing {}: {e}", self.job.out.display()))
    }

    fn finish(&mut self, ctx: &egui::Context) {
        self.done = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}
