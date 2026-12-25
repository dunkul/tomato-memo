// Rust 명령과 Tauri 창 API는 이 파일에서만 부른다.
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";

export const NOTE_COLORS = ["yellow", "green", "pink", "purple", "blue", "gray"] as const;
export type NoteColor = (typeof NOTE_COLORS)[number];

export const NOTE_COLOR_NAMES: Record<NoteColor, string> = {
  yellow: "노랑",
  green: "초록",
  pink: "분홍",
  purple: "보라",
  blue: "파랑",
  gray: "회색",
};

export interface Note {
  id: string;
  content: string;
  color: NoteColor;
  revision: number;
  createdAt: number;
  updatedAt: number;
}

export interface WindowState {
  x: number;
  y: number;
  width: number;
  height: number;
  isVisible: boolean;
  isCollapsed: boolean;
  alwaysOnTop: boolean;
}

export interface NoteView {
  note: Note;
  window: WindowState;
}

/** 목록 창에 보여줄 요약. 내용 전체는 오지 않는다. */
export interface NoteSummary {
  id: string;
  color: NoteColor;
  title: string;
  preview: string;
  updatedAt: number;
  deletedAt: number | null;
  isVisible: boolean;
}

/** 탭 창의 탭 하나. */
export interface TabSummary {
  id: string;
  color: NoteColor;
  title: string;
}

export interface TabsView {
  tabs: TabSummary[];
  /** 처음 열 탭. 메모가 없으면 null. */
  selected: string | null;
}

/** 탭 우클릭 메뉴에서 고른 것. */
export interface TabsMenuAction {
  action: "color" | "delete";
  id: string;
  color: NoteColor | null;
}

/** 내보낸 결과. folder는 새로 만든 폴더다. */
export interface ExportResult {
  folder: string;
  written: number;
  failed: number;
}

/** 백업의 종류. daily는 하루 한 번 자동 백업이다. */
export type BackupKind = "daily" | "beforeRestore" | "beforeMigration";

export interface BackupFile {
  name: string;
  kind: BackupKind;
  /** 만든 때(밀리초). */
  createdAt: number;
  size: number;
}

export type { UnlistenFn };

export const api = {
  currentLabel: (): string => getCurrentWindow().label,
  startDragging: () => getCurrentWindow().startDragging(),

  /** 화면을 다 그렸다는 알림. 이때 창이 보인다. */
  windowReady: () => invoke<void>("window_ready"),

  // 메모 창
  getNote: () => invoke<NoteView>("get_note"),
  saveContent: (content: string) => invoke<number>("save_content", { content }),
  setColor: (color: NoteColor) => invoke<number>("set_color", { color }),
  setAlwaysOnTop: (value: boolean) => invoke<void>("set_always_on_top", { value }),
  setCollapsed: (value: boolean) => invoke<void>("set_collapsed", { value }),
  /** 저장을 마친 뒤 부른다. 성공하면 이 창이 닫힌다. */
  hideNote: () => invoke<void>("hide_note"),
  /** 저장을 마친 뒤 부른다. 성공하면 이 창이 닫힌다. */
  trashNote: () => invoke<void>("trash_note"),
  showNoteMenu: () => invoke<void>("show_note_menu"),
  createNoteNear: () => invoke<void>("create_note_near"),
  flushDone: (requestId: number, ok: boolean) => invoke<void>("flush_done", { requestId, ok }),

  /** 우클릭 메뉴에서 삭제를 골랐다. 저장한 뒤 휴지통으로 보낸다. */
  onDeleteRequest: (handler: (label: string | null) => void) =>
    listen<{ label: string | null }>("note:delete-request", (e) => handler(e.payload.label)),
  /** 숨기라는 요청. label이 null이면 모든 메모 창이 대상이다. */
  onHideRequest: (handler: (label: string | null) => void) =>
    listen<{ label: string | null }>("note:hide-request", (e) => handler(e.payload.label)),
  /** 종료나 보기 방식을 바꾸기 전에 입력 중인 내용을 저장하라는 요청. */
  onFlushRequest: (handler: (requestId: number) => void) =>
    listen<number>("note:flush-request", (e) => handler(e.payload)),
  /** 저장을 확인한 뒤 창을 닫지 않기로 했다. 잠근 입력을 푼다. */
  onFlushRelease: (handler: (requestId: number) => void) =>
    listen<number>("note:flush-release", (e) => handler(e.payload)),

  // 목록 창
  listNotes: (query: string, trash: boolean) => invoke<NoteSummary[]>("list_notes", { query, trash }),
  /** 바탕화면에 띄우고 앞으로 가져온다. 숨긴 메모도 다시 띄운다. */
  openNote: (id: string) => invoke<void>("open_note", { id }),
  restoreNote: (id: string) => invoke<void>("restore_note", { id }),
  /** 확인 창을 띄우고, 영구 삭제했으면 true. */
  purgeNote: (id: string) => invoke<boolean>("purge_note", { id }),
  /** 폴더를 고르게 하고 모든 메모를 내보낸다. 폴더를 고르지 않았으면 null. */
  exportNotes: () => invoke<ExportResult | null>("export_notes"),
  listBackups: () => invoke<BackupFile[]>("list_backups"),
  /** 확인 창을 띄우고, 복원했으면 true. 메모 창은 닫혔다가 다시 열린다. */
  restoreBackup: (name: string) => invoke<boolean>("restore_backup", { name }),
  backupNow: () => invoke<void>("backup_now"),
  openBackupFolder: () => invoke<void>("open_backup_folder"),
  getAutostart: () => invoke<boolean>("get_autostart"),
  setAutostart: (enabled: boolean) => invoke<void>("set_autostart", { enabled }),
  appVersion: () => getVersion(),
  /** 목록 창을 처음 열 때 고를 탭. Rust가 창을 만들며 넣어 둔다. */
  initialListTab: (): string => (window as { __tomatoListTab?: string }).__tomatoListTab ?? "notes",
  /** 이미 열린 목록 창에서 이 탭을 열라는 요청. 트레이의 "설정"이 보낸다. */
  onListTab: (handler: (tab: string) => void) => listen<string>("list:tab", (e) => handler(e.payload)),
  onNotesChanged: (handler: () => void) => listen<null>("notes-changed", () => handler()),

  // 탭 창. 여러 메모를 다루므로 메모 id를 넘긴다.
  tabsList: () => invoke<TabsView>("tabs_list"),
  tabsGetNote: (id: string) => invoke<Note>("tabs_get_note", { id }),
  tabsSave: (id: string, content: string) => invoke<number>("tabs_save", { id, content }),
  tabsSelect: (id: string) => invoke<void>("tabs_select", { id }),
  /** 새 메모를 만들고 그 id를 돌려준다. */
  tabsCreate: () => invoke<string>("tabs_create"),
  tabsSetColor: (id: string, color: NoteColor) => invoke<number>("tabs_set_color", { id, color }),
  /** 그 탭의 저장을 마친 뒤 부른다. */
  tabsTrash: (id: string) => invoke<void>("tabs_trash", { id }),
  tabsMenu: (id: string) => invoke<void>("tabs_menu", { id }),
  /** 저장을 마친 뒤 부른다. 성공하면 탭 창이 닫힌다. */
  tabsClose: () => invoke<void>("tabs_close"),
  /** 목록 창이나 트레이에서 이 메모의 탭을 열라고 했다. */
  onTabsSelect: (handler: (id: string) => void) => listen<string>("tabs:select", (e) => handler(e.payload)),
  onTabsMenu: (handler: (action: TabsMenuAction) => void) =>
    listen<TabsMenuAction>("tabs:menu", (e) => handler(e.payload)),
};
