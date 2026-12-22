mod correction;
mod profile;
mod rollup;

#[cfg(test)]
mod correction_test;

pub use correction::{
    infer_corrections_from_buffer, practice_errors, BigramAttempt, CorrectionCandidate, Inference,
    Inferrer, KeyBufferEntry, CORRECTION_WINDOW_SECS, MAX_DELAY_MS, MIN_DELAY_MS, WORD_DELETE_KEY,
};
pub use profile::{ErrorProfile, SubstitutionPair, WeakBigram};
pub use rollup::{
    apply_inference, infer_batch, rollup_batch, rollup_practice_corrections, rollup_session,
    MARKER_EVENT,
};
