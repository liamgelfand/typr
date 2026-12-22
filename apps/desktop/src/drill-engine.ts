import { QUOTES } from "./quotes";
import type { DrillCard, TypingMiss, WeakBigram } from "./types";

// A bank of common English words. Practice and drills are always built from
// these real words — we never synthesise random letter combinations.
const WORD_BANK = `the of and to a in is it you that he was for on are with as his they at be this from i have or by one had not but what all were when we there can an your which their said if do will each about how up out them then she many some so these would other into has more her two like him see time could no make than first been its who now people my made over did down only way find use may water long little very after words called just where most know get through back much before go good new write our used me man too any day same right look think also around another came come work three must because does part even place well such here take why help put different away again off went old number great tell men say small every found still between name should home big give air line set own under read last never us left end along while might next sound below saw something thought both few those always looked show large often together asked house don world going want school important until form food keep children feet land side without boy once animal life enough took sometimes four head above kind began almost live page got earth need far hand high year mother light parts country father let night following picture being study second eye soon times story boys since white days ever paper hard near sentence better best across during today others however sure means knew it`
  .split(/\s+/)
  .filter((w) => w.length > 0);

const MORE_WORDS = `able accept account act add against age agree allow answer arm art ask attack bad bag ball bank bar base bed believe belong bill bird bit black blood blue board boat body bone book born box bread break bring brother build burn buy call camp card care carry case catch cause cell center century certain chair chance change check choose city class clean clear close cold color community company complete condition consider contain control cook cool copy corner cost course cover create cross crowd cut dark data deal dear decide deep describe design develop die dinner direct doctor dog door double draw dream dress drink drive drop dry early east easy eat edge effect egg either else energy engine enjoy entire equal evening event exact example expect explain face fact fall family farm fast fear feel field fight fill film final fine finger fire fish fit floor flow fly foot force forest forget forward free fresh friend front fruit full fun future game garden gas gate gave gift girl glad glass gold gone grass green ground group grow guess gun hair half hall happy hat heart heat heavy held hill hit hold hole hope horse hot hour huge human hundred hurt ice idea inch include increase inside instead iron island job join joy jump key kill kitchen knee lady lake language late laugh law lay lead learn leave leg length less letter level lie lift list listen local lock lot love low machine main major mark market matter meal meet member metal middle mile milk million mind minute miss modern moment money month moon morning mountain mouth move music nation nature neck needle neighbor news nice noise north nose note nothing notice object ocean office oil open order outside pair park pass past pattern pay peace period person pick piece plan plant play point poor port power present press pretty price print problem produce program public pull pure push quick quiet quite race rain raise ran reach ready real reason record red remember rest rich ride ring rise river road rock roll room root round row rule run safe sail salt sand save scale science sea season seat seem sell send sense serve seven several shape share sharp sheet shell ship shoe shop shore short shoulder sight sign silver simple sing sister sit six size skin sky sleep slow smile snow soft soil soldier solve son song south space speak special speed spell spend spot spread spring square stand star start state station stay steel step stick stone stop store straight strange stream street strong subject success sugar summer sun supply surface sweet swim table tail talk tall teach team ten test thank thick thin thing third thousand throw tie tiny tire tone tool top total touch town track trade train travel tree trip trouble truck true try turn twenty type unit upon usual valley value voice vowel wait walk wall war warm wash watch wave wear weather week weight west wheel whole wide wife wild win wind window winter wire wish woman wonder wood worry wrong yard yellow young zero`
  .split(/\s+/)
  .filter((w) => w.length > 0);

// Pre-compute lowercase, de-duplicated word list.
export const WORDS = Array.from(
  new Set([...WORD_BANK, ...MORE_WORDS].map((w) => w.toLowerCase()))
);

function randItem<T>(arr: T[]): T {
  return arr[Math.floor(Math.random() * arr.length)];
}

function wordsContaining(fragment: string): string[] {
  return WORDS.filter((w) => w.includes(fragment));
}

/** Only letter-pair bigrams make sense as a typing focus. */
function usableBigrams(weak: WeakBigram[]): string[] {
  return weak.map((w) => w.bigram.toLowerCase()).filter((bg) => /^[a-z]{2}$/.test(bg));
}

export type PracticeMode = "words" | "capitals" | "numbers" | "code" | "quote" | "timed";

/** Time limits (seconds) offered by timed mode. */
export const TIMED_DURATIONS = [15, 30, 60] as const;

export const PRACTICE_MODES: { id: PracticeMode; label: string }[] = [
  { id: "words", label: "Words" },
  { id: "capitals", label: "Capitals + punctuation" },
  { id: "numbers", label: "Numbers" },
  { id: "code", label: "Code symbols" },
  { id: "quote", label: "Quotes" },
  { id: "timed", label: "Timed test" },
];

/** Symbols used by the code mode. */
export const CODE_SYMBOLS = "{}()[];:=<>/\\|&_-+*";

/** A real word, ~65% of the time one that exercises a weak bigram. */
function pickWord(focus: string[]): string {
  if (focus.length > 0 && Math.random() < 0.65) {
    const matches = wordsContaining(randItem(focus));
    if (matches.length > 0) return randItem(matches);
  }
  return randItem(WORDS);
}

function randInt(lo: number, hi: number): number {
  return lo + Math.floor(Math.random() * (hi - lo + 1));
}

function codeToken(focus: string[]): string {
  const a = pickWord(focus);
  const b = pickWord(focus);
  const n = randInt(0, 99);
  const templates = [
    () => `${a}(${b})`,
    () => `${a}[${n}]`,
    () => `${a}_${b}`,
    () => `${a}=${b};`,
    () => `{${a}}`,
    () => `${a}<${b}>`,
    () => `${a}:${b}`,
    () => `${a}->${b}`,
    () => `${a}&&${b}`,
    () => `${a}||${b}`,
    () => `${a}+${n}`,
    () => `${a}*${b}`,
    () => `${a}/${b}`,
    () => `${a}-${n}`,
    () => `${a}\\${b}`,
    () => `${a}()`,
    () => "{}",
    () => "[]",
    () => "();",
  ];
  return randItem(templates)();
}

function numberToken(): string {
  const r = Math.random();
  if (r < 0.15) return `${randInt(0, 99)}.${randInt(0, 99)}`;
  if (r < 0.5) return String(randInt(0, 99));
  if (r < 0.8) return String(randInt(100, 999));
  return String(randInt(1000, 99999));
}

function sentenceCase(w: string): string {
  return w.charAt(0).toUpperCase() + w.slice(1);
}

function capitalsLine(focus: string[], words: number): string {
  const out: string[] = [];
  let sinceStart = 0;
  let sentenceLen = randInt(4, 8);
  for (let i = 0; i < words; i++) {
    let w = pickWord(focus);
    if (sinceStart === 0) w = sentenceCase(w);
    sinceStart++;
    if (i === words - 1 || sinceStart >= sentenceLen) {
      w += randItem([".", ".", ".", "?", "!"]);
      sinceStart = 0;
      sentenceLen = randInt(4, 8);
    } else if (sinceStart >= 2 && Math.random() < 0.2) {
      w += randItem([",", ";", ":"]);
    }
    out.push(w);
  }
  return out.join(" ");
}

/**
 * Build a practice line. Weak bigrams bias the real words used in every mode
 * (the words themselves are always genuine — never synthetic syllables); the
 * other modes add sentence case + punctuation, number tokens, or code-symbol
 * tokens.
 */
export function generatePracticeText(
  weak: WeakBigram[] = [],
  words = 14,
  mode: PracticeMode = "words"
): string {
  if (mode === "quote") return randItem(QUOTES);
  const focus = usableBigrams(weak).slice(0, 6);
  if (mode === "capitals") return capitalsLine(focus, words);

  const out: string[] = [];
  let last = "";
  for (let i = 0; i < words; i++) {
    let tok: string;
    if (mode === "numbers") tok = Math.random() < 0.55 ? numberToken() : pickWord(focus);
    else if (mode === "code") tok = codeToken(focus);
    else tok = pickWord(focus);

    // Avoid an immediate repeat for nicer-reading lines.
    if (tok === last) {
      i--;
      continue;
    }
    out.push(tok);
    last = tok;
  }
  return out.join(" ");
}

/**
 * Build a drill line for a single bigram out of real words that contain it,
 * padded with common words if the bigram is rare. No raw bigram bursts, no
 * synthetic syllables.
 */
export function generateDrillText(bigram: string, words = 14): string {
  const bg = bigram.toLowerCase();
  const matches = [...wordsContaining(bg)];
  // shuffle matches for variety
  for (let i = matches.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [matches[i], matches[j]] = [matches[j], matches[i]];
  }

  const out: string[] = [];
  let last = "";
  for (let i = 0; i < words; i++) {
    let word: string;
    if (matches.length > 0 && (Math.random() < 0.7 || out.length < 2)) {
      word = matches[i % matches.length];
    } else {
      word = randItem(WORDS);
    }
    if (word === last && WORDS.length > 1) {
      i--;
      continue;
    }
    out.push(word);
    last = word;
  }
  return out.join(" ");
}

export function generateDrillsFromWeakBigrams(
  weak: WeakBigram[],
  limit = 10
): DrillCard[] {
  const now = Math.floor(Date.now() / 1000);
  return weak.slice(0, limit).map((w) => ({
    id: `drill-${w.bigram}`,
    prompt: generateDrillText(w.bigram),
    target_keys: w.bigram,
    ease: 2.5,
    interval_days: 0,
    repetitions: 0,
    due_at: now,
  }));
}

/**
 * Derive an SM-2 quality score (0–5) from measured typing performance, so the
 * user never has to self-grade a drill.
 */
export function qualityFromPerformance(accuracy: number, errors: number): number {
  if (errors === 0 && accuracy >= 99) return 5;
  if (accuracy >= 97) return 4;
  if (accuracy >= 93) return 3;
  if (accuracy >= 88) return 2;
  if (accuracy >= 80) return 1;
  return 0;
}

const TARGET_WEIGHT = 0.7;

/**
 * Accuracy (0–100) on a drill's target bigram: of the places the bigram occurs
 * in `prompt`, the share where it wasn't missed. A miss counts when the
 * intended bigram (prev + expected) equals the target; several misses at one
 * position count once. Returns null if the bigram doesn't occur.
 */
export function targetBigramAccuracy(
  prompt: string,
  bigram: string,
  misses: TypingMiss[]
): number | null {
  const chars = Array.from(prompt.toLowerCase());
  const bg = Array.from(bigram.toLowerCase());
  if (bg.length !== 2) return null;
  const at = (i: number) => i > 0 && chars[i - 1] === bg[0] && chars[i] === bg[1];
  let occurrences = 0;
  for (let i = 1; i < chars.length; i++) if (at(i)) occurrences++;
  if (occurrences === 0) return null;
  const missed = new Set<number>();
  for (const m of misses) {
    if (m.index !== undefined && at(m.index)) missed.add(m.index);
  }
  return ((occurrences - missed.size) / occurrences) * 100;
}

/**
 * SM-2 quality for a drill run: accuracy is blended 70% target-bigram /
 * 30% overall (overall only, if the bigram never occurred).
 */
export function drillQuality(
  prompt: string,
  bigram: string,
  misses: TypingMiss[],
  overallAccuracy: number,
  overallErrors: number
): number {
  const target = targetBigramAccuracy(prompt, bigram, misses);
  const blended =
    target === null
      ? overallAccuracy
      : TARGET_WEIGHT * target + (1 - TARGET_WEIGHT) * overallAccuracy;
  return qualityFromPerformance(blended, overallErrors);
}

export function sm2Review(card: DrillCard, quality: number): DrillCard {
  let { ease, interval_days, repetitions } = card;

  if (quality < 3) {
    repetitions = 0;
    interval_days = 1;
  } else {
    if (repetitions === 0) interval_days = 1;
    else if (repetitions === 1) interval_days = 6;
    else interval_days = Math.round(interval_days * ease);
    repetitions += 1;
  }

  ease = Math.max(
    1.3,
    ease + (0.1 - (5 - quality) * (0.08 + (5 - quality) * 0.02))
  );

  return {
    ...card,
    ease,
    interval_days,
    repetitions,
    due_at: Math.floor(Date.now() / 1000) + interval_days * 86400,
  };
}
