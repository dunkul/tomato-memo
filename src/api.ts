// Rust 명령과 Tauri 창 API는 이 파일에서만 부른다.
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

export type { UnlistenFn };

export const api = {
  currentLabel: (): string => getCurrentWindow().label,
  startDragging: () => getCurrentWindow().startDragging(),

  getNote: () => invoke<NoteView>("get_note"),
  noteReady: () => invoke<void>("note_ready"),
  saveContent: (content: string) => invoke<number>("save_content", { content }),
  setColor: (color: NoteColor) => invoke<number>("set_color", { color }),
  setAlwaysOnTop: (value: boolean) => invoke<void>("set_always_on_top", { value }),
  setCollapsed: (value: boolean) => invoke<void>("set_collapsed", { value }),
  /** 저장을 마친 뒤 부른다. 성공하면 이 창이 닫힌다. */
  hideNote: () => invoke<void>("hide_note"),
  createNoteNear: () => invoke<void>("create_note_near"),
  flushDone: (requestId: number, ok: boolean) => invoke<void>("flush_done", { requestId, ok }),

  /** 숨기라는 요청. label이 null이면 모든 메모 창이 대상이다. */
  onHideRequest: (handler: (label: string | null) => void) =>
    listen<{ label: string | null }>("note:hide-request", (e) => handler(e.payload.label)),
  /** 종료 전에 입력 중인 내용을 저장하라는 요청. */
  onFlushRequest: (handler: (requestId: number) => void) =>
    listen<number>("note:flush-request", (e) => handler(e.payload)),
};
