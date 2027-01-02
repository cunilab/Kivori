//! Part 2 readings derived from the existing native AI and media services.

use std::collections::{HashMap, VecDeque};

use solmarin_model::desk::MediaStatus;
use solmarin_protocol::bobber::displays::{
    Forecast, LimitKind, Media, MediaState, MediaText, UsageDetail, UsageDetails, Welcome,
};
use solmarin_protocol::bobber::LocalTime;

use crate::platform::MediaObserver;

use super::{headline, is_stale, same_reset, window_kind, AgentKey, Snapshot, RESET_JITTER_MS};
use crate::ai::clock::Now;
use crate::ai::model::{SessionState, UsageWindow, WindowKind};

const MINUTE: u64 = 60_000;
const DAY: u64 = 24 * 60 * MINUTE;
const FIVE_HOUR_SPAN: u64 = 20 * MINUTE;
const FIVE_HOUR_GAP: u64 = 15 * MINUTE;
const RECENT: u64 = 60 * MINUTE;
/// How long the device goes on showing a message's content.
const DEVICE_KEEPS: u64 = 3_000;

#[derive(Clone, Copy)]
struct Reading {
    at: u64,
    used: f64,
}

#[derive(Default)]
struct History {
    reset: u64,
    readings: VecDeque<Reading>,
}

impl History {
    fn observe(&mut self, reset: u64, reading: Reading) {
        if !same_reset(Some(self.reset), Some(reset)) {
            self.readings.clear();
        }
        if let Some(last) = self.readings.back() {
            if last.at == reading.at {
                return;
            }
            // A provider may move the end of an unused window until its first use.
            if last.used == 0.0
                || last.at > reading.at
                || reading.at - last.at >= FIVE_HOUR_GAP
                || reading.used < last.used
            {
                self.readings.clear();
            }
        }
        if self.readings.is_empty() {
            self.reset = reset;
        }
        while self
            .readings
            .front()
            .is_some_and(|first| reading.at - first.at > RECENT)
            || self.readings.len() >= 24
        {
            self.readings.pop_front();
        }
        self.readings.push_back(reading);
    }

    fn estimate(&self, reading: Reading, reset: u64) -> Estimate {
        let Some(first) = self.readings.front() else {
            return Estimate::Learning;
        };
        if reading.used == 0.0 {
            return Estimate::Lasts;
        }
        let span = reading.at.saturating_sub(first.at);
        let growth = reading.used - first.used;
        if span < FIVE_HOUR_SPAN || (growth > 0.0 && growth < 2.0) {
            return Estimate::Learning;
        }
        project(reading, span, growth, reset)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Estimate {
    Unavailable,
    Learning,
    Lasts,
    MayRunOut(u64),
}

fn project(reading: Reading, span: u64, growth: f64, reset: u64) -> Estimate {
    if growth == 0.0 {
        return Estimate::Lasts;
    }
    let remaining_ms = (100.0 - reading.used) * span as f64 / growth;
    let projected = reading.at.saturating_add(remaining_ms.ceil() as u64);
    if projected < reset {
        Estimate::MayRunOut(projected)
    } else {
        Estimate::Lasts
    }
}

fn weekly(window_start: u64, reading: Reading, reset: u64) -> Estimate {
    let span = reading.at.saturating_sub(window_start);
    if span < DAY {
        return Estimate::Learning;
    }
    project(reading, span, reading.used, reset)
}

fn observed(window: &UsageWindow, at: u64, wall: u64) -> Option<(u64, u64, Reading)> {
    let reset = window.resets_at.filter(|&reset| reset > wall)?;
    let duration = u64::from(window.window_minutes.filter(|&minutes| minutes != 0)?) * MINUTE;
    let start = reset.checked_sub(duration)?;
    let earliest = if window.kind == WindowKind::FiveHour {
        start.saturating_sub(RESET_JITTER_MS)
    } else {
        start
    };
    if at < earliest || at > wall || !window.used_percent.is_finite() {
        return None;
    }
    Some((
        start,
        reset,
        Reading {
            at,
            used: window.used_percent.clamp(0.0, 100.0),
        },
    ))
}

#[derive(Default)]
pub struct UsageHistory {
    five_hours: HashMap<(String, Option<String>), History>,
    /// Ignores the last pre-suspend reading when we reconnect before the vendor has answered.
    sleep_at: Option<u64>,
}

impl UsageHistory {
    pub fn suspended(&mut self, wall: u64) {
        self.five_hours.clear();
        self.sleep_at = Some(wall);
    }

    pub fn details(
        &mut self,
        session: u32,
        usage_seq: u16,
        snapshot: &Snapshot,
        now: Now,
        local_at: impl Fn(u64) -> Option<LocalTime>,
    ) -> UsageDetails {
        let mut result = UsageDetails {
            session,
            usage_seq,
            ..Default::default()
        };
        self.five_hours
            .retain(|(id, _), _| snapshot.accounts.iter().any(|account| &account.id == id));
        for (account, detail) in snapshot.accounts.iter().zip(&mut result.accounts) {
            let usage = &account.usage;
            let fresh = usage
                .read_at
                .filter(|_| account.enabled && !is_stale(usage, now.wall));
            if !account.enabled {
                self.five_hours.retain(|(id, _), _| *id != account.id);
            }
            if let Some(at) = fresh.filter(|&at| self.sleep_at.is_none_or(|sleep| at > sleep)) {
                let mut observe = |window: &UsageWindow| {
                    if let Some((_, reset, reading)) = observed(window, at, now.wall) {
                        self.five_hours
                            .entry((account.id.clone(), window.label.clone()))
                            .or_default()
                            .observe(reset, reading);
                    }
                };
                if account.provider == super::Provider::Antigravity {
                    for window in usage
                        .windows
                        .iter()
                        .filter(|window| window.kind == WindowKind::FiveHour)
                    {
                        observe(window);
                    }
                } else if let Some(window) = window_kind(usage, WindowKind::FiveHour, now.wall) {
                    observe(window);
                }
            }
            let Some(window) = headline(usage, now.wall).filter(|_| account.enabled) else {
                continue;
            };
            let observation = fresh.and_then(|at| observed(window, at, now.wall));
            let estimate = match observation {
                Some((start, reset, reading)) if window.kind == WindowKind::Weekly => {
                    weekly(start, reading, reset)
                }
                Some((_, reset, reading)) if window.kind == WindowKind::FiveHour => self
                    .five_hours
                    .get(&(account.id.clone(), window.label.clone()))
                    .filter(|history| same_reset(Some(history.reset), Some(reset)))
                    .map_or(Estimate::Learning, |history| {
                        history.estimate(reading, reset)
                    }),
                _ => Estimate::Unavailable,
            };
            let local_parts = |at: u64| {
                local_at(at).map(|time| {
                    let minute = u16::from(time.time.hour) * 60 + u16::from(time.time.minute);
                    (minute, Some(time.weekday))
                })
            };
            let reset = window.resets_at.and_then(local_parts);
            let (forecast, forecast_weekday) = match estimate {
                Estimate::Learning => {
                    // Older firmware ignores this field for Learning. New firmware can show the
                    // local weekday on which the first full day of the window has passed.
                    let first_day = observation
                        .filter(|_| window.kind == WindowKind::Weekly)
                        .and_then(|(start, _, _)| local_parts(start + DAY))
                        .and_then(|(_, weekday)| weekday);
                    (Forecast::Learning, first_day)
                }
                Estimate::Lasts => (Forecast::Lasts, None),
                // The projected time has passed, or would while the device still shows it: nothing to
                // say until the next reading.
                Estimate::MayRunOut(at) if at <= now.wall + DEVICE_KEEPS => {
                    (Forecast::Learning, Some(0))
                }
                Estimate::MayRunOut(at) => local_parts(at)
                    .map_or((Forecast::Unavailable, None), |(minute, weekday)| {
                        (Forecast::MayRunOut(minute), weekday)
                    }),
                Estimate::Unavailable => (Forecast::Unavailable, None),
            };
            *detail = UsageDetail {
                headline: match window.kind {
                    WindowKind::Weekly => LimitKind::Week,
                    WindowKind::FiveHour => LimitKind::FiveHours,
                    WindowKind::Other
                    | WindowKind::Scoped
                    | WindowKind::Monthly
                    | WindowKind::Budget => LimitKind::Other,
                },
                reset_minute: reset.map(|(minute, _)| minute),
                reset_weekday: reset.and_then(|(_, weekday)| weekday),
                forecast,
                forecast_weekday,
            };
        }
        result
    }
}

#[derive(Default)]
pub struct Absence {
    since: Option<u64>,
    finished: HashMap<AgentKey, u64>,
    locked: bool,
    next_id: u32,
}

impl Absence {
    pub fn clear(&mut self) {
        self.since = None;
        self.finished.clear();
        self.locked = false;
    }

    pub fn lock(&mut self, at: u64) {
        self.locked = true;
        if self
            .since
            .is_none_or(|old| at.saturating_sub(old) < 5 * MINUTE)
        {
            self.finished.clear();
            self.since = Some(at);
        }
    }

    pub fn observe(&mut self, snapshot: &Snapshot) {
        if let Some(since) = self.since {
            for agent in snapshot
                .sessions
                .iter()
                .filter(|agent| agent.state == SessionState::Finished && agent.since >= since)
            {
                self.finished
                    .entry(agent.key.clone())
                    .or_insert(agent.since);
            }
        }
    }

    pub fn idle(&mut self, age: u64, now: u64, snapshot: &Snapshot) -> Option<Welcome> {
        self.observe(snapshot);
        if self.locked {
            return None;
        }
        let input = now.saturating_sub(age);
        let welcome = match self.since {
            Some(since) if input.saturating_sub(since) >= 5 * MINUTE => {
                self.returned(input, snapshot)
            }
            // A new input arrived during a short pause. The tolerance covers OS and worker clocks.
            Some(since) if input.saturating_sub(since) >= 1_000 => {
                self.clear();
                None
            }
            _ => None,
        };
        self.since.get_or_insert(input);
        self.observe(snapshot);
        welcome
    }

    pub fn unlock(&mut self, now: u64, snapshot: &Snapshot) -> Option<Welcome> {
        if !self.locked {
            return None;
        }
        self.observe(snapshot);
        self.returned(now, snapshot)
    }

    fn returned(&mut self, at: u64, snapshot: &Snapshot) -> Option<Welcome> {
        let since = self.since?;
        let finished = self
            .finished
            .values()
            .filter(|&&finished_at| finished_at <= at)
            .count();
        self.clear();
        let needs_you = snapshot
            .sessions
            .iter()
            .filter(|agent| {
                agent.state == SessionState::NeedsYou && (since..=at).contains(&agent.since)
            })
            .count();
        if finished == 0 && needs_you == 0 {
            return None;
        }
        self.next_id = self.next_id.wrapping_add(1);
        Some(Welcome {
            session: 0,
            id: self.next_id,
            finished: finished.min(usize::from(u16::MAX)) as u16,
            needs_you: needs_you.min(usize::from(u16::MAX)) as u16,
            minutes: (at.saturating_sub(since) / MINUTE).min(u64::from(u16::MAX)) as u16,
        })
    }
}

pub fn media(session: u32, source: &dyn MediaObserver) -> Media {
    let (status, track) = source.snapshot();
    let state = match status {
        Some(MediaStatus::Playing) => MediaState::Playing,
        Some(MediaStatus::Paused) => MediaState::Paused,
        Some(MediaStatus::Stopped) => MediaState::Stopped,
        None => MediaState::Unknown,
    };
    let mut data = Media {
        session,
        state,
        ..Media::default()
    };
    if matches!(state, MediaState::Playing | MediaState::Paused) {
        if let Some(track) = track {
            data.title = music_text(&track.title);
            data.artist = music_text(&track.artist);
        }
    }
    data
}

fn music_text(text: &str) -> MediaText {
    let mut output = String::new();
    let mut unreadable = 0;
    let mut readable = 0;
    let mut space = false;
    let mut double_kana = false;
    let mut chars = text.chars().take(256).peekable();
    while let Some(character) = chars.next() {
        if character.is_whitespace() {
            space = !output.is_empty();
            double_kana = false;
            continue;
        }
        let folded = kana(character.to_lowercase().next().unwrap_or(character));
        let next = chars.peek().copied().map(kana);
        let mut latin = [0; 4];
        let mut syllable = String::new();
        let piece = if matches!(folded, 'ο' | 'ό') && matches!(next, Some('υ' | 'ύ' | 'Υ')) {
            chars.next();
            "ou"
        } else if folded == 'っ' {
            double_kana = true;
            continue;
        } else if folded == 'ー' {
            if let Some(vowel) = output.chars().last().filter(|&c| "aeiou".contains(c)) {
                output.push(vowel);
            }
            continue;
        } else if character.is_ascii_alphanumeric() || "'&-.,()!?/:".contains(character) {
            character.encode_utf8(&mut latin)
        } else if let Some(piece) = transliterate(folded) {
            let vowel = match next {
                Some('ゃ') => Some('a'),
                Some('ゅ') => Some('u'),
                Some('ょ') => Some('o'),
                _ => None,
            };
            if let Some((stem, vowel)) = piece
                .strip_suffix('i')
                .zip(vowel)
                .filter(|(stem, _)| !stem.is_empty() && ('ぁ'..='ゖ').contains(&folded))
            {
                chars.next();
                syllable.push_str(stem);
                if !matches!(stem, "sh" | "ch" | "j") {
                    syllable.push('y');
                }
                syllable.push(vowel);
                &syllable
            } else {
                piece
            }
        } else if hangul(folded, &mut syllable) {
            &syllable
        } else {
            if character.is_alphanumeric() {
                unreadable += 1;
                space = !output.is_empty();
            }
            continue;
        };
        if piece.bytes().any(|byte| byte.is_ascii_alphanumeric()) {
            readable += 1;
        }
        if space {
            output.push(' ');
            space = false;
        }
        if std::mem::take(&mut double_kana) && ('ぁ'..='ゖ').contains(&folded) {
            if let Some(initial) = piece.chars().next().filter(|&c| !"aeiou".contains(c)) {
                output.push(if piece.starts_with("ch") {
                    't'
                } else {
                    initial
                });
            }
        }
        if character.is_uppercase() && !character.is_ascii() {
            let mut letters = piece.chars();
            output.extend(letters.next().map(|letter| letter.to_ascii_uppercase()));
            output.extend(letters);
        } else {
            output.push_str(piece);
        }
    }
    if readable == 0 || readable < unreadable {
        MediaText::default()
    } else {
        MediaText::from_ascii(&output)
    }
}

fn kana(character: char) -> char {
    if ('\u{30a1}'..='\u{30f6}').contains(&character) {
        char::from_u32(u32::from(character) - 0x60).unwrap_or(character)
    } else {
        character
    }
}

fn transliterate(character: char) -> Option<&'static str> {
    Some(match character {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' | 'α' | 'ά' | 'а' | 'あ' | 'ぁ' => {
            "a"
        }
        'æ' => "ae",
        'ç' | 'ć' | 'č' => "c",
        'ð' | 'đ' | 'ď' | 'δ' | 'д' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' | 'ε' | 'έ' | 'е' | 'э' | 'え' | 'ぇ' => {
            "e"
        }
        'ğ' | 'γ' | 'г' => "g",
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' | 'ı' | 'η' | 'ή' | 'ι' | 'ί' | 'ϊ' | 'ΐ' | 'и' | 'і'
        | 'い' | 'ぃ' => "i",
        'ł' | 'λ' | 'л' => "l",
        'ñ' | 'ń' | 'ν' | 'н' | 'ん' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' | 'ο' | 'ό' | 'ω' | 'ώ' | 'о' | 'お'
        | 'ぉ' => "o",
        'œ' => "oe",
        'ř' | 'ρ' | 'р' => "r",
        'ś' | 'š' | 'ş' | 'σ' | 'ς' | 'с' => "s",
        'ß' => "ss",
        'ť' | 'ţ' | 'τ' | 'т' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' | 'у' | 'う' | 'ぅ' => "u",
        'ý' | 'ÿ' | 'υ' | 'ύ' | 'ϋ' | 'ΰ' | 'ы' | 'й' => "y",
        'ź' | 'ż' | 'ž' | 'ζ' | 'з' => "z",
        'β' | 'в' => "v",
        'θ' | 'þ' => "th",
        'κ' | 'к' => "k",
        'μ' | 'м' => "m",
        'ξ' => "x",
        'π' | 'п' => "p",
        'φ' | 'ф' => "f",
        'χ' | 'х' => "kh",
        'ψ' => "ps",
        'б' => "b",
        'ё' => "yo",
        'ж' => "zh",
        'ц' => "ts",
        'ч' => "ch",
        'ш' => "sh",
        'щ' => "shch",
        'ю' => "yu",
        'я' => "ya",
        'ї' => "yi",
        'є' => "ye",
        'ґ' => "g",
        'ъ' | 'ь' | 'っ' => "",
        'か' => "ka",
        'き' => "ki",
        'く' => "ku",
        'け' => "ke",
        'こ' => "ko",
        'さ' => "sa",
        'し' => "shi",
        'す' => "su",
        'せ' => "se",
        'そ' => "so",
        'た' => "ta",
        'ち' => "chi",
        'つ' => "tsu",
        'て' => "te",
        'と' => "to",
        'な' => "na",
        'に' => "ni",
        'ぬ' => "nu",
        'ね' => "ne",
        'の' => "no",
        'は' => "ha",
        'ひ' => "hi",
        'ふ' => "fu",
        'へ' => "he",
        'ほ' => "ho",
        'ま' => "ma",
        'み' => "mi",
        'む' => "mu",
        'め' => "me",
        'も' => "mo",
        'や' | 'ゃ' => "ya",
        'ゆ' | 'ゅ' => "yu",
        'よ' | 'ょ' => "yo",
        'ら' => "ra",
        'り' => "ri",
        'る' => "ru",
        'れ' => "re",
        'ろ' => "ro",
        'わ' | 'ゎ' => "wa",
        'を' => "o",
        'ゐ' => "wi",
        'ゑ' => "we",
        'が' => "ga",
        'ぎ' => "gi",
        'ぐ' => "gu",
        'げ' => "ge",
        'ご' => "go",
        'ざ' => "za",
        'じ' | 'ぢ' => "ji",
        'ず' | 'づ' => "zu",
        'ぜ' => "ze",
        'ぞ' => "zo",
        'だ' => "da",
        'で' => "de",
        'ど' => "do",
        'ば' => "ba",
        'び' => "bi",
        'ぶ' => "bu",
        'べ' => "be",
        'ぼ' => "bo",
        'ぱ' => "pa",
        'ぴ' => "pi",
        'ぷ' => "pu",
        'ぺ' => "pe",
        'ぽ' => "po",
        'ゔ' => "vu",
        'ゕ' => "ka",
        'ゖ' => "ke",
        '\u{2018}' | '\u{2019}' => "'",
        '\u{2013}' | '\u{2014}' => "-",
        _ => return None,
    })
}

fn hangul(character: char, syllable: &mut String) -> bool {
    const INITIAL: [&str; 19] = [
        "g", "kk", "n", "d", "tt", "r", "m", "b", "pp", "s", "ss", "", "j", "jj", "ch", "k", "t",
        "p", "h",
    ];
    const VOWEL: [&str; 21] = [
        "a", "ae", "ya", "yae", "eo", "e", "yeo", "ye", "o", "wa", "wae", "oe", "yo", "u", "wo",
        "we", "wi", "yu", "eu", "ui", "i",
    ];
    const FINAL: [&str; 28] = [
        "", "k", "k", "k", "n", "n", "n", "t", "l", "k", "m", "l", "l", "l", "p", "l", "m", "p",
        "p", "t", "t", "ng", "t", "t", "k", "t", "p", "t",
    ];
    if !('가'..='힣').contains(&character) {
        return false;
    }
    let index = (u32::from(character) - u32::from('가')) as usize;
    syllable.push_str(INITIAL[index / 588]);
    syllable.push_str(VOWEL[index % 588 / 28]);
    syllable.push_str(FINAL[index % 28]);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::bobber::{AgentReading, Reading as AccountReading};
    use crate::ai::model::Provider;
    use crate::ai::service::UsageDto;
    use crate::platform::NowPlaying;
    use solmarin_model::desk::ClockTime;

    fn clock(at: u64) -> Option<LocalTime> {
        Some(LocalTime {
            time: ClockTime {
                hour: (at / (60 * MINUTE) % 24) as u8,
                minute: (at / MINUTE % 60) as u8,
                second: 0,
            },
            month: 12,
            day: 27,
            weekday: 7,
        })
    }

    /// The track changes between a read of the status and a read of the title.
    struct ChangingTrack;

    impl MediaObserver for ChangingTrack {
        fn status(&self) -> Option<MediaStatus> {
            Some(MediaStatus::Playing)
        }
        fn now_playing(&self) -> Option<NowPlaying> {
            Some(NowPlaying {
                title: "next".into(),
                artist: "other".into(),
            })
        }
        fn snapshot(&self) -> (Option<MediaStatus>, Option<NowPlaying>) {
            (
                Some(MediaStatus::Paused),
                Some(NowPlaying {
                    title: "song".into(),
                    artist: "band".into(),
                }),
            )
        }
    }

    #[test]
    fn music_takes_the_state_and_the_track_from_one_reading() {
        let data = media(1, &ChangingTrack);
        assert_eq!(data.state, MediaState::Paused);
        assert_eq!(data.title, music_text("song"));
        assert_eq!(data.artist, music_text("band"));
    }

    #[test]
    fn weekly_uses_elapsed_days_and_survives_restart_sleep_and_flat_readings() {
        let start = 10 * DAY;
        let reset = start + 7 * DAY;
        let at = |day, used| Reading {
            at: start + day,
            used,
        };
        assert_eq!(weekly(start, at(DAY / 2, 20.0), reset), Estimate::Learning);
        assert_eq!(weekly(start, at(3 * DAY, 20.0), reset), Estimate::Lasts);
        assert_eq!(weekly(start, at(3 * DAY, 0.0), reset), Estimate::Lasts);
        assert_eq!(
            weekly(start, at(3 * DAY, 60.0), reset),
            Estimate::MayRunOut(start + 5 * DAY)
        );
    }

    fn usage(
        kind: WindowKind,
        minutes: Option<u32>,
        read_at: u64,
        reset: u64,
        used: f64,
    ) -> Snapshot {
        Snapshot {
            test: None,
            sessions: vec![],
            accounts: vec![AccountReading {
                id: "account".into(),
                name: "Claude".into(),
                provider: Provider::Claude,
                enabled: true,
                usage: UsageDto {
                    tokens_today: None,
                    windows: vec![UsageWindow {
                        kind,
                        label: None,
                        used_percent: used,
                        resets_at: Some(reset),
                        window_minutes: minutes,
                    }],
                    read_at: Some(read_at),
                    problem: None,
                    stale: false,
                    reading: false,
                    ..UsageDto::default()
                },
            }],
        }
    }

    #[test]
    fn an_early_weekly_forecast_names_the_day_it_can_start() {
        let reset = 14 * DAY;
        let start = reset - 7 * DAY;
        let at = start + DAY / 2;
        let snapshot = usage(WindowKind::Weekly, Some(10_080), at, reset, 10.0);
        let detail = UsageHistory::default()
            .details(1, 2, &snapshot, Now { wall: at, up: at }, |when| {
                let mut local = clock(when)?;
                local.weekday = (when / DAY % 7) as u8 + 1;
                Some(local)
            })
            .accounts[0];
        assert_eq!(detail.forecast, Forecast::Learning);
        assert_eq!(detail.forecast_weekday, Some(2));
    }

    #[test]
    fn five_hour_history_after_restart_recovers_with_four_normal_poll_intervals() {
        let mut history = UsageHistory::default();
        let reset = DAY + 300 * MINUTE;
        for minute in [80u64, 85, 90, 95, 100] {
            let at = DAY + minute * MINUTE;
            let snapshot = usage(
                WindowKind::FiveHour,
                Some(300),
                at,
                reset,
                minute as f64 - 10.0,
            );
            let forecast = history
                .details(1, 2, &snapshot, Now { wall: at, up: at }, clock)
                .accounts[0]
                .forecast;
            assert_eq!(forecast == Forecast::Learning, minute < 100);
        }
    }

    #[test]
    fn unused_five_hour_window_lasts_until_use_starts_a_stable_window() {
        let start = DAY;
        let duration = 300 * MINUTE;
        let mut history = UsageHistory::default();
        let mut estimate = |elapsed, reset, used| {
            let at = start + elapsed;
            let mut snapshot = usage(WindowKind::FiveHour, Some(300), at, reset, used);
            snapshot.accounts[0].provider = Provider::Codex;
            history
                .details(1, 2, &snapshot, Now { wall: at, up: at }, clock)
                .accounts[0]
                .forecast
        };
        assert_eq!(estimate(0, start + duration, 0.0), Forecast::Lasts);
        assert_eq!(
            estimate(60_000, start + duration + 60_000, 0.0),
            Forecast::Lasts
        );

        let first_use = 88_000;
        let reset = start + first_use + duration;
        for (minutes, jitter, used) in [(0, 1000, 1.0), (5, 0, 4.0), (10, 1000, 7.0), (15, 0, 10.0)]
        {
            assert_eq!(
                estimate(first_use + minutes * MINUTE, reset + jitter, used),
                Forecast::Learning
            );
        }
        assert!(matches!(
            estimate(first_use + 20 * MINUTE, reset, 13.0),
            Forecast::MayRunOut(_)
        ));

        assert_eq!(
            estimate(first_use + duration, reset + duration, 0.0),
            Forecast::Lasts
        );
        assert_eq!(
            estimate(first_use + duration + MINUTE, reset + duration, 1.0),
            Forecast::Learning
        );
    }

    #[test]
    fn a_projected_time_that_has_passed_is_not_shown_while_the_next_reading_is_awaited() {
        let start = DAY;
        let reset = start + 300 * MINUTE;
        let mut history = UsageHistory::default();
        let mut estimate = |read: u64, now: u64, used| {
            let at = start + read * MINUTE;
            let wall = start + now * MINUTE;
            let snapshot = usage(WindowKind::FiveHour, Some(300), at, reset, used);
            history
                .details(1, 2, &snapshot, Now { wall, up: wall }, clock)
                .accounts[0]
                .forecast
        };
        for (minutes, used) in [(0, 79.0), (5, 84.0), (10, 89.0), (15, 94.0)] {
            estimate(minutes, minutes, used);
        }
        // 20 points in 20 minutes and one point left: out one minute after this reading.
        assert!(matches!(estimate(20, 20, 99.0), Forecast::MayRunOut(_)));
        assert_eq!(estimate(20, 21, 99.0), Forecast::Learning);
        assert_eq!(estimate(20, 24, 99.0), Forecast::Learning);
    }

    #[test]
    fn a_projected_time_that_bobber_could_still_show_once_it_has_passed_is_not_sent() {
        let start = DAY;
        let reset = start + 300 * MINUTE;
        let mut history = UsageHistory::default();
        let mut estimate = |read: u64, used, wall| {
            let at = start + read * MINUTE;
            let snapshot = usage(WindowKind::FiveHour, Some(300), at, reset, used);
            history
                .details(1, 2, &snapshot, Now { wall, up: wall }, clock)
                .accounts[0]
                .forecast
        };
        for (minutes, used) in [(0, 79.0), (5, 84.0), (10, 89.0), (15, 94.0)] {
            estimate(minutes, used, start + minutes * MINUTE);
        }
        // Out one minute after the reading at minute 20. Bobber shows a message for up to 3 s.
        let out = start + 21 * MINUTE;
        assert!(matches!(
            estimate(20, 99.0, out - 4_000),
            Forecast::MayRunOut(_)
        ));
        assert_eq!(estimate(20, 99.0, out - 3_000), Forecast::Learning);
    }

    #[test]
    fn five_hour_forecast_uses_real_reads_and_recovers_after_gaps_sleep_and_reset() {
        let start = DAY;
        let reset = start + 300 * MINUTE;
        let mut history = UsageHistory::default();
        let estimate = |history: &mut UsageHistory, minutes: u64, reset, used| {
            let at = start + minutes * MINUTE;
            let snapshot = usage(WindowKind::FiveHour, Some(300), at, reset, used);
            history
                .details(1, 2, &snapshot, Now { wall: at, up: at }, clock)
                .accounts[0]
                .forecast
        };
        for (minutes, used) in [(0, 40.0), (5, 45.0), (10, 50.0), (15, 56.0)] {
            assert_eq!(
                estimate(&mut history, minutes, reset, used),
                Forecast::Learning
            );
            assert_eq!(
                estimate(&mut history, minutes, reset, used),
                Forecast::Learning
            );
        }
        assert!(matches!(
            estimate(&mut history, 20, reset, 61.0),
            Forecast::MayRunOut(_)
        ));
        assert_eq!(estimate(&mut history, 40, reset, 62.0), Forecast::Learning);
        for minute in [45, 50, 55] {
            assert_eq!(
                estimate(&mut history, minute, reset, 62.0),
                Forecast::Learning
            );
        }
        assert_eq!(estimate(&mut history, 60, reset, 62.0), Forecast::Lasts);
        history.suspended(start + 61 * MINUTE);
        assert_eq!(estimate(&mut history, 60, reset, 62.0), Forecast::Learning);
        assert_eq!(estimate(&mut history, 65, reset, 66.0), Forecast::Learning);
        assert_eq!(estimate(&mut history, 70, reset, 64.0), Forecast::Learning);
        assert_eq!(
            estimate(&mut history, 301, reset + 300 * MINUTE, 0.0),
            Forecast::Lasts
        );
        let at = start + 320 * MINUTE;
        let unknown = usage(WindowKind::FiveHour, None, at, reset * 2, 65.0);
        assert_eq!(
            history
                .details(1, 2, &unknown, Now { wall: at, up: at }, clock)
                .accounts[0]
                .forecast,
            Forecast::Unavailable
        );
    }

    #[test]
    fn welcome_counts_actual_distinct_finishes_before_return_and_current_requests() {
        let mut tracker = Absence::default();
        let agent = |session: &str, since, state| AgentReading {
            key: AgentKey {
                account: "a".into(),
                session: session.into(),
            },
            since,
            state,
            started_at: None,
        };
        let mut snapshot = Snapshot::default();
        tracker.lock(3 * MINUTE);
        snapshot.sessions = vec![agent("earlier", 2 * MINUTE, SessionState::Finished)];
        tracker.observe(&snapshot);
        snapshot.sessions = vec![agent("done", 5 * MINUTE, SessionState::Finished)];
        tracker.observe(&snapshot);
        tracker.observe(&snapshot);
        snapshot.sessions = vec![
            agent("later", 14 * MINUTE, SessionState::Finished),
            agent("waiting", 7 * MINUTE, SessionState::NeedsYou),
        ];
        let welcome = tracker.unlock(13 * MINUTE, &snapshot).unwrap();
        assert_eq!(
            (welcome.finished, welcome.needs_you, welcome.minutes),
            (1, 1, 10)
        );
        assert!(tracker.unlock(14 * MINUTE, &snapshot).is_none());
    }

    #[test]
    fn music_romanizes_supported_scripts_and_uses_an_empty_label_for_unreadable_tracks() {
        for (name, romanized) in [
            ("Björk ✨", "Bjork"),
            ("Μουσική", "Mousiki"),
            ("Юрий", "Yuriy"),
            ("ハルカ", "haruka"),
            ("キャット", "kyatto"),
            ("コーヒー", "koohii"),
            ("서울", "seoul"),
            ("歌曲 🐈", ""),
            ("🎶", ""),
        ] {
            assert_eq!(music_text(name).text(), romanized);
        }
        let long = "H".repeat(85);
        assert_eq!(music_text(&long).text().len(), 64);
        assert!(music_text(&long).text().ends_with('~'));
    }
}
