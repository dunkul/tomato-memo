// 줄 앞의 꾸밈 표시(기획서 3.1.1)를 읽는다. 메모는 글자 그대로 저장하고, 화면에서만 표시를 꾸민다.
// 줄 안의 꾸밈(굵게, 링크 등)은 하지 않는다.
// 표시를 읽는 규칙은 Rust의 `plain_line`과 같다.

const BOXES = ["[ ]", "[x]", "[X]"];

function isBlank(c: string | undefined): boolean {
  return c === " " || c === "\t";
}

type Marker =
  | { kind: "heading"; level: 1 | 2 | 3; text: string }
  | { kind: "task"; checked: boolean; text: string }
  | { kind: "bullet"; text: string }
  | { kind: "text"; text: string };

/** 앞뒤 공백을 뺀 줄에서 표시를 읽는다. text도 앞뒤 공백이 없다. */
function readMarker(trimmed: string): Marker {
  let hashes = 0;
  while (trimmed[hashes] === "#") hashes += 1;
  if (hashes >= 1 && hashes <= 3 && (hashes === trimmed.length || isBlank(trimmed[hashes]))) {
    return { kind: "heading", level: hashes as 1 | 2 | 3, text: trimmed.slice(hashes).trim() };
  }
  if (trimmed === "-" || trimmed === "*") return { kind: "bullet", text: "" };
  if (!trimmed.startsWith("- ") && !trimmed.startsWith("* ")) return { kind: "text", text: trimmed };
  const rest = trimmed.slice(2).trimStart();
  for (const box of BOXES) {
    if (rest.startsWith(box) && (rest.length === box.length || isBlank(rest[box.length]))) {
      return { kind: "task", checked: box !== "[ ]", text: rest.slice(box.length).trim() };
    }
  }
  return { kind: "bullet", text: rest };
}

function withoutCr(line: string): string {
  return line.endsWith("\r") ? line.slice(0, -1) : line;
}

/** 줄 앞 표시의 자리. from은 표시가 시작하는 곳(들여쓰기 뒤), to는 글자가 시작하는 곳이다. */
export type LineMarker =
  | { kind: "heading"; from: number; to: number; level: 1 | 2 | 3 }
  | { kind: "task"; from: number; to: number; checked: boolean; boxAt: number }
  | { kind: "bullet"; from: number; to: number };

/** 한 줄(줄바꿈 글자 없이)의 표시 자리를 찾는다. 표시가 없으면 null. */
export function lineMarker(line: string): LineMarker | null {
  const shown = withoutCr(line);
  const trimmed = shown.trim();
  const marker = readMarker(trimmed);
  if (marker.kind === "text") return null;
  const from = shown.length - shown.trimStart().length;
  const skipBlank = (at: number) => {
    while (at < shown.length && /\s/.test(shown[at])) at += 1;
    return at;
  };
  if (marker.kind === "heading") {
    return { kind: "heading", from, to: skipBlank(from + marker.level), level: marker.level };
  }
  if (trimmed.length === 1) return { kind: "bullet", from, to: from + 1 };
  const afterBullet = skipBlank(from + 2);
  if (marker.kind === "bullet") return { kind: "bullet", from, to: afterBullet };
  return { kind: "task", from, to: skipBlank(afterBullet + 3), checked: marker.checked, boxAt: afterBullet };
}

/** 줄 앞의 표시를 뺀 글자. 제목과 미리보기에 쓴다. */
export function plainLine(line: string): string {
  return readMarker(line.trim()).text;
}

/** 표시를 빼고도 글자가 남는 첫 줄이 제목이다. 없으면 "새 메모". Rust의 `title_of`와 같은 규칙이다. */
export function titleOf(content: string): string {
  for (const line of content.split("\n")) {
    const text = plainLine(line);
    if (text) return text;
  }
  return "새 메모";
}

/**
 * 한 줄의 표시를 prefix로 바꾼다(슬래시 메뉴). 들여쓰기와 글자는 그대로 둔다.
 * caret은 줄 안의 커서 위치이고, 바뀐 줄에서 같은 글자 앞에 오도록 옮긴 위치를 돌려준다.
 */
export function replaceMarker(line: string, caret: number, prefix: string): { line: string; caret: number } {
  const marker = lineMarker(line);
  const indentEnd = marker ? marker.from : line.length - line.trimStart().length;
  const bodyStart = marker ? marker.to : indentEnd;
  const head = line.slice(0, indentEnd) + prefix;
  return { line: head + line.slice(bodyStart), caret: head.length + Math.max(0, caret - bodyStart) };
}
