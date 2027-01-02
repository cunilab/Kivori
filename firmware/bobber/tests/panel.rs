//! What the panel shows after pictures that were only partly sent.
//!
//! The board draws only what moves onto the picture it kept and sends only the tiles that changed.
//! This plays its loop with a panel in memory: sends that break off, the nudge's tile written
//! straight to the screen, brightness, account and display changes. Each time a send gets through
//! whole, the panel has to hold exactly what a full drawing gives.

use solmarin_bobber::app::{LinkState, Picture, Screen};
use solmarin_bobber::brightness::Brightness;
use solmarin_bobber::canvas::{Canvas, PIXELS};
use solmarin_bobber::screens::{draw_cached, draw_next};
use solmarin_bobber::tiles::{Block, Tiles};
use solmarin_protocol::bobber::{Limit, Name, Usage};
use solmarin_usage_renderer::picture::TouchMotion;
use solmarin_usage_renderer::sea_text::{SeaText, STORAGE_PIXELS};

const SIDE: usize = 240;
/// Where the board writes the nudge's tile.
const CUE: (usize, usize) = (224, 112);

struct Board {
    framebuffer: Vec<u16>,
    panel: Vec<u16>,
    tiles: Tiles,
    words: SeaText,
    storage: Vec<u16>,
    /// A second display that saw the same pictures and draws each one whole: what the panel should
    /// hold, with Asa as far along between two steps.
    mirror: SeaText,
    mirror_storage: Vec<u16>,
    full: Vec<u16>,
    dim: Brightness,
    random: u32,
    whole_sends: usize,
    broken_sends: usize,
}

impl Board {
    fn new() -> Self {
        Self {
            framebuffer: vec![0; PIXELS],
            panel: vec![0xBEEF; PIXELS],
            tiles: Tiles::new(),
            words: SeaText::new(),
            storage: vec![0; STORAGE_PIXELS],
            mirror: SeaText::new(),
            mirror_storage: vec![0; STORAGE_PIXELS],
            full: vec![0; PIXELS],
            dim: Brightness::new(5),
            random: 7,
            whole_sends: 0,
            broken_sends: 0,
        }
    }

    fn below(&mut self, limit: u32) -> u32 {
        self.random = self.random.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (self.random >> 16) % limit
    }

    fn brightness(&mut self, step: u8) {
        self.dim = Brightness::new(step);
        self.tiles.invalidate_all();
    }

    /// The nudge's tile goes straight to the panel, and the board then counts that tile as unsent.
    fn cue(panel: &mut [u16]) {
        for y in CUE.1..CUE.1 + 16 {
            panel[y * SIDE + CUE.0..y * SIDE + CUE.0 + 16].fill(0x7D9F);
        }
    }

    /// Sends what changed. After `blocks` of them the transfer breaks off in the middle of one,
    /// and `cue` says before which block the nudge's tile cuts in.
    fn send(&mut self, blocks: usize, cue: Option<usize>) -> bool {
        let (panel, dim, frame) = (&mut self.panel, &self.dim, &self.framebuffer);
        let mut sent = 0;
        let mut cued = false;
        let mut complete = self.tiles.changed(frame, |block: Block| {
            if cue == Some(sent) {
                Self::cue(panel);
                cued = true;
            }
            let (x0, x1) = (usize::from(block.x0), usize::from(block.x1));
            let (y0, y1) = (usize::from(block.y0), usize::from(block.y1));
            let whole = sent < blocks;
            let rows = if whole {
                y1 - y0 + 1
            } else {
                (y1 - y0 + 1).div_ceil(2)
            };
            for y in y0..y0 + rows {
                for x in x0..=x1 {
                    panel[y * SIDE + x] = dim.pixel(frame[y * SIDE + x], x, y);
                }
            }
            sent += 1;
            whole
        });
        if cued {
            self.tiles.invalidate_at(CUE.0 as u16, CUE.1 as u16);
            complete = false;
        }
        complete
    }

    /// One turn of the board's loop, with a send that may break off.
    fn turn(&mut self, picture: &Picture, time_ms: u64) {
        let mut canvas = Canvas::new(&mut self.framebuffer);
        draw_next(
            &mut canvas,
            picture,
            time_ms,
            &mut self.words,
            &mut self.storage,
        );
        self.full.fill(0);
        draw_cached(
            &mut Canvas::new(&mut self.full),
            picture,
            time_ms,
            &mut self.mirror,
            &mut self.mirror_storage,
        );
        let blocks = match self.below(3) {
            0 => self.below(4) as usize,
            _ => usize::MAX,
        };
        let cue = (self.below(9) == 0).then(|| self.below(3) as usize);
        if self.send(blocks, cue) {
            self.whole_sends += 1;
            self.check(picture, time_ms);
        } else {
            self.broken_sends += 1;
        }
    }

    /// A send that gets through, and then the panel against a full drawing.
    fn settle(&mut self, picture: &Picture, time_ms: u64) {
        self.turn(picture, time_ms);
        assert!(self.send(usize::MAX, None));
        self.check(picture, time_ms);
    }

    fn check(&self, picture: &Picture, time_ms: u64) {
        let full = &self.full;
        let wrong = (0..PIXELS)
            .find(|&at| self.panel[at] != self.dim.pixel(full[at], at % SIDE, at / SIDE));
        assert_eq!(
            wrong.map(|at| (at % SIDE, at / SIDE)),
            None,
            "{:?} account {} {:?} at {time_ms} ms",
            picture.screen,
            picture.account,
            picture.motion
        );
    }
}

fn limit(left: u8) -> Limit {
    Limit::Fresh {
        left,
        valid_ms: 1_000,
    }
}

/// Two accounts whose seas differ in height, numbers and words.
fn picture(screen: Screen) -> Picture {
    let mut usage = Usage {
        count: 2,
        ..Usage::default()
    };
    for (account, (name, week, five)) in usage
        .accounts
        .iter_mut()
        .zip([("Claude", 88, 40), ("Codex work", 26, 72)])
    {
        account.name = Name::from_text(name);
        account.week = limit(week);
        account.five_hours = limit(five);
        account.headline = limit(week);
    }
    Picture {
        link: LinkState::Connected(1),
        screen,
        has_usage: true,
        usage,
        ..Picture::default()
    }
}

#[test]
fn the_panel_matches_a_full_drawing_after_partly_sent_pictures() {
    let mut board = Board::new();
    let sea = picture(Screen::LivingSea);
    let mut time = 0;
    let mut play = |board: &mut Board, picture: &Picture, turns: usize| {
        for _ in 0..turns {
            // Long enough apart for Asa to lean another way.
            time += 211;
            board.turn(picture, time);
        }
        time += 211;
        board.settle(picture, time);
    };

    play(&mut board, &sea, 60);
    let mut other = sea;
    other.account = 1;
    play(&mut board, &other, 20);
    play(&mut board, &picture(Screen::SeaA), 20);
    play(&mut board, &picture(Screen::Clock), 4);
    play(&mut board, &sea, 8);
    let mut nudged = sea;
    nudged.motion = TouchMotion::Nudge;
    play(&mut board, &nudged, 3);
    play(&mut board, &sea, 12);
    for step in [1, 3, 5] {
        board.brightness(step);
        play(&mut board, &sea, 6);
    }
    // The numbers change, then the limit is no longer known.
    for left in [61, 60, 9, 0, 100] {
        let mut changed = sea;
        changed.usage.accounts[0].week = limit(left);
        changed.usage.accounts[0].headline = limit(left);
        play(&mut board, &changed, 6);
    }
    let mut unknown = sea;
    unknown.usage.accounts[0].week = Limit::Unknown;
    unknown.usage.accounts[0].five_hours = Limit::Unknown;
    unknown.usage.accounts[0].headline = Limit::Unknown;
    play(&mut board, &unknown, 12);
    play(&mut board, &sea, 12);

    assert!(board.broken_sends > 20, "{}", board.broken_sends);
    assert!(board.whole_sends > 60, "{}", board.whole_sends);
}
