import { invoke } from "@tauri-apps/api/core";
import type {
  CaptureStatus,
  CsvKind,
  DailyProgress,
  DailySummary,
  DrillCard,
  ErrorProfile,
  KeyStat,
  RunRecord,
  SessionSummary,
  TypingRun,
  TypingStats,
} from "./types";

export const api = {
  getOnboardingComplete: () =>
    invoke<boolean>("get_onboarding_complete"),
  setOnboardingComplete: () => invoke<void>("set_onboarding_complete"),
  startCapture: () => invoke<CaptureStatus>("start_capture"),
  stopCapture: () => invoke<CaptureStatus>("stop_capture"),
  togglePause: () => invoke<CaptureStatus>("toggle_pause_capture"),
  getCaptureStatus: () => invoke<CaptureStatus>("get_capture_status"),
  getErrorProfile: () => invoke<ErrorProfile>("get_error_profile"),
  getSessions: () => invoke<SessionSummary[]>("get_sessions"),
  getRunHistory: (days: number) => invoke<RunRecord[]>("get_run_history", { days }),
  getDailySummary: (days: number) =>
    invoke<DailySummary[]>("get_daily_summary", { days }),
  getKeyStats: () => invoke<KeyStat[]>("get_key_stats"),
  getBlocklist: () => invoke<string[]>("get_blocklist"),
  addBlocklist: (pattern: string) =>
    invoke<void>("add_blocklist_pattern", { pattern }),
  removeBlocklist: (pattern: string) =>
    invoke<void>("remove_blocklist_pattern", { pattern }),
  exportData: () => invoke<string>("export_data"),
  deleteAllData: () => invoke<void>("delete_all_data"),
  recordTyping: (run: TypingRun) =>
    invoke<TypingStats>("record_typing", { run }),
  getDueDrills: () => invoke<DrillCard[]>("get_due_drills"),
  getAllDrillCards: () => invoke<DrillCard[]>("get_all_drill_cards"),
  saveDrillCards: (cards: DrillCard[]) =>
    invoke<void>("save_drill_cards", { cards }),
  getSetting: (key: string) => invoke<string | null>("get_setting", { key }),
  setSetting: (key: string, value: string) =>
    invoke<void>("set_setting", { key, value }),
  getDailyProgress: () => invoke<DailyProgress>("get_daily_progress"),
  exportCsv: (kind: CsvKind) => invoke<string>("export_csv", { kind }),
  getEventCount: () => invoke<number>("get_event_count"),
  getStoreRawEvents: () => invoke<boolean>("get_store_raw_events"),
  setStoreRawEvents: (enabled: boolean) =>
    invoke<void>("set_store_raw_events", { enabled }),
};
