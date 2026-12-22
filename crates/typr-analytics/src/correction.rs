use serde::{Deserialize, Serialize};

/// A backspace only counts as fixing a typo if the replacement key follows
/// within this many seconds; otherwise it's just editing.
pub const CORRECTION_WINDOW_SECS: f64 = 2.0;
/// Inter-key gaps outside this range aren't typing speed: anything longer is
/// a thinking pause, anything shorter is a chord or key bounce.
pub const MIN_DELAY_MS: f64 = 5.0;
pub const MAX_DELAY_MS: f64 = 2000.0;
/// Longest run of letters held before the oldest bigrams are committed.
const MAX_WORD_LEN: usize = 64;

/// Synthetic key the capture layer sends for Ctrl/Alt+Backspace (word delete).
pub const WORD_DELETE_KEY: &str = "CtrlBackspace";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyBufferEntry {
    pub key: String,
    pub ts: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CorrectionCandidate {
    pub typed_bigram: String,
    pub intended_bigram: Option<String>,
    pub confidence: f64,
    pub source: String,
}

/// One bigram the user typed and kept. `delay_ms` is set only when both keys
/// were pressed back to back within the timing range.
#[derive(Debug, Clone, PartialEq)]
pub struct BigramAttempt {
    pub bigram: String,
    pub delay_ms: Option<f64>,
}

/// What the inferrer learned from some keystrokes. Each correction is also an
/// (erroneous) attempt at its intended bigram; that attempt is not repeated in
/// `attempts`.
#[derive(Debug, Clone, Default)]
pub struct Inference {
    pub attempts: Vec<BigramAttempt>,
    pub corrections: Vec<CorrectionCandidate>,
}

enum KeyClass {
    Char(char),
    Space,
    Backspace,
    WordDelete,
    /// Modifiers: they don't move the caret or produce text.
    Ignore,
    /// Anything else (Return, Tab, arrows, punctuation, clicks, unknown keys)
    /// ends the current run so unrelated keys are never paired.
    Break,
}

fn classify(key: &str) -> KeyClass {
    match key {
        " " => KeyClass::Space,
        "Backspace" => KeyClass::Backspace,
        WORD_DELETE_KEY => KeyClass::WordDelete,
        "ShiftLeft" | "ShiftRight" | "CapsLock" | "ControlLeft" | "ControlRight" | "Alt"
        | "AltGr" | "MetaLeft" | "MetaRight" | "Function" => KeyClass::Ignore,
        _ => {
            let mut chars = key.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_alphanumeric() => {
                    KeyClass::Char(c.to_lowercase().next().unwrap_or(c))
                }
                _ => KeyClass::Break,
            }
        }
    }
}

#[derive(Debug, Clone)]
struct TypedChar {
    c: char,
    ts: f64,
    /// Delay from the previous char, if it was typed right before this one.
    delay_ms: Option<f64>,
    /// The pair ending here was already recorded through a correction.
    counted: bool,
}

/// Backspaces seen since the last typed char, waiting for a replacement.
#[derive(Debug, Clone)]
struct PendingFix {
    /// Char before the earliest deleted one, if still in the word.
    prev: Option<char>,
    /// Earliest deleted char: the one presumed wrong.
    wrong: char,
    ts: f64,
    deleted: usize,
}

/// Streaming passive-correction inference. Keeps the current word between
/// calls so corrections and timing pairs survive batch boundaries; hold one
/// per capture session and feed it every batch in order.
///
/// Bigram attempts for a word are only emitted once it can no longer be
/// edited with plain backspaces (the next word starts, or a break key), so
/// deleted typos don't count as attempts at the garbage they produced.
#[derive(Debug, Clone, Default)]
pub struct Inferrer {
    word: Vec<TypedChar>,
    /// Spaces typed after `word`; it's held so backspacing over them can
    /// reopen it.
    trailing_spaces: usize,
    pending: Option<PendingFix>,
    /// The last key event was a char appended to `word`.
    last_was_char: bool,
    /// Window the last key came from (`None` until the first key).
    context: Option<Option<String>>,
}

impl Inferrer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed one key press (as named by the capture layer) at `ts` seconds.
    pub fn push(&mut self, key: &str, ts: f64, out: &mut Inference) {
        match classify(key) {
            KeyClass::Char(c) => self.push_char(c, ts, out),
            KeyClass::Space => {
                if !self.word.is_empty() {
                    self.trailing_spaces += 1;
                }
                self.pending = None;
                self.last_was_char = false;
            }
            KeyClass::Backspace => self.backspace(ts),
            KeyClass::WordDelete => self.discard(),
            KeyClass::Ignore => {}
            KeyClass::Break => self.break_run(out),
        }
    }

    /// Note which window the next key goes to; switching windows ends the
    /// current run, since the caret is somewhere else entirely.
    pub fn set_context(&mut self, context: Option<&str>, out: &mut Inference) {
        if let Some(prev) = &self.context {
            if prev.as_deref() != context {
                self.break_run(out);
            }
        }
        self.context = Some(context.map(str::to_owned));
    }

    /// Commit whatever is held (end of session).
    pub fn finish(&mut self, out: &mut Inference) {
        self.break_run(out);
    }

    fn push_char(&mut self, c: char, ts: f64, out: &mut Inference) {
        if self.trailing_spaces > 0 {
            self.commit(out);
        }
        let mut counted = false;
        if let Some(fix) = self.pending.take() {
            if ts - fix.ts < CORRECTION_WINDOW_SECS && c != fix.wrong {
                if let Some(prev) = fix.prev {
                    out.corrections.push(CorrectionCandidate {
                        typed_bigram: format!("{prev}{}", fix.wrong),
                        intended_bigram: Some(format!("{prev}{c}")),
                        confidence: if fix.deleted == 1 { 0.75 } else { 0.6 },
                        source: "backspace".into(),
                    });
                    counted = true;
                }
            }
        }
        let delay_ms = if self.last_was_char {
            self.word
                .last()
                .map(|p| (ts - p.ts) * 1000.0)
                .filter(|d| (MIN_DELAY_MS..=MAX_DELAY_MS).contains(d))
        } else {
            None
        };
        self.word.push(TypedChar {
            c,
            ts,
            delay_ms,
            counted,
        });
        self.last_was_char = true;

        if self.word.len() > MAX_WORD_LEN {
            if let Some(a) = attempt(&self.word[0], &self.word[1]) {
                out.attempts.push(a);
            }
            self.word.remove(0);
        }
    }

    fn backspace(&mut self, ts: f64) {
        self.last_was_char = false;
        if self.trailing_spaces > 0 {
            // Deleting the space(s) after a word reopens it.
            self.trailing_spaces -= 1;
            self.pending = None;
            return;
        }
        self.pending = self.word.pop().map(|x| PendingFix {
            prev: self.word.last().map(|p| p.c),
            wrong: x.c,
            ts,
            deleted: self.pending.as_ref().map_or(0, |p| p.deleted) + 1,
        });
    }

    /// Drop the held word without counting it (it was deleted).
    fn discard(&mut self) {
        self.word.clear();
        self.trailing_spaces = 0;
        self.pending = None;
        self.last_was_char = false;
    }

    fn break_run(&mut self, out: &mut Inference) {
        self.commit(out);
        self.pending = None;
        self.last_was_char = false;
    }

    fn commit(&mut self, out: &mut Inference) {
        out.attempts
            .extend(self.word.windows(2).filter_map(|w| attempt(&w[0], &w[1])));
        self.word.clear();
        self.trailing_spaces = 0;
    }
}

fn attempt(a: &TypedChar, b: &TypedChar) -> Option<BigramAttempt> {
    (!b.counted).then(|| BigramAttempt {
        bigram: format!("{}{}", a.c, b.c),
        delay_ms: b.delay_ms,
    })
}

/// Infer corrections from a complete keystroke buffer using backspace
/// heuristics: typed X, backspace, then Y within the window means the user
/// meant `prev`+Y but typed `prev`+X.
pub fn infer_corrections_from_buffer(buffer: &[KeyBufferEntry]) -> Vec<CorrectionCandidate> {
    let mut inferrer = Inferrer::new();
    let mut out = Inference::default();
    for entry in buffer {
        inferrer.push(&entry.key, entry.ts, &mut out);
    }
    inferrer.finish(&mut out);
    out.corrections
}

/// Compare practice input against target for ground-truth errors.
pub fn practice_errors(target: &str, typed: &str) -> Vec<CorrectionCandidate> {
    let mut results = Vec::new();
    let t_chars: Vec<char> = target.chars().collect();
    let y_chars: Vec<char> = typed.chars().collect();
    let len = t_chars.len().min(y_chars.len());

    for i in 1..len {
        if t_chars[i] != y_chars[i] {
            let intended = format!("{}{}", t_chars[i - 1], t_chars[i]);
            let typed_bg = format!("{}{}", y_chars[i - 1], y_chars[i]);
            results.push(CorrectionCandidate {
                typed_bigram: typed_bg,
                intended_bigram: Some(intended),
                confidence: 1.0,
                source: "practice".into(),
            });
        }
    }

    results
}
