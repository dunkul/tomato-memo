// 꾸며 보이기(기획서 3.1.1). 메모는 글자 그대로 저장하고, 보여줄 때만 줄 앞의 표시를 꾸민다.
// 줄 안의 꾸밈(굵게, 링크 등)은 하지 않는다. 글자는 Vue가 텍스트로만 넣으므로 HTML로 해석되지 않는다.
// 표시를 읽는 규칙은 Rust의 `plain_line`과 같다.

export type Line =
  | { kind: "heading"; line: number; raw: string; level: 1 | 2 | 3; text: string }
  | { kind: "task"; line: number; raw: string; indent: number; checked: boolean; text: string }
  | { kind: "bullet"; line: number; raw: string; indent: number; text: string }
  | { kind: "text"; line: number; raw: string; text: string };

const MAX_INDENT = 6;
const BOXES = ["[ ]", "[x]", "[X]"];

function isBlank(c: string | undefined): boolean {
  return c === " " || c === "\t";
}

/** 줄 앞 공백을 들여쓰기 단계로 바꾼다. 공백 2칸이나 탭 하나가 한 단계다. */
function indentOf(line: string): number {
  let width = 0;
  for (const c of line) {
    if (c === " ") width += 1;
    else if (c === "\t") width += 2;
    else break;
  }
  return Math.min(Math.floor(width / 2), MAX_INDENT);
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

/** 내용을 줄마다 나눠 꾸밀 모양을 정한다. */
export function parseLines(content: string): Line[] {
  return content.split("\n").map((raw, line) => {
    const shown = withoutCr(raw);
    const marker = readMarker(shown.trim());
    switch (marker.kind) {
      case "heading":
        return { ...marker, line, raw };
      case "task":
      case "bullet":
        return { ...marker, line, raw, indent: indentOf(shown) };
      case "text":
        // 표시가 없는 줄은 앞 공백까지 그대로 보인다.
        return { kind: "text", line, raw, text: shown };
    }
  });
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
 * 체크 상자를 바꾼 내용을 돌려준다. 그 줄이 `raw`와 다르면(그사이 바뀌었으면) null.
 * 상자 안의 글자 하나만 바꾸고 나머지는 그대로 둔다.
 */
export function toggleTask(content: string, line: number, raw: string): string | null {
  const lines = content.split("\n");
  if (lines[line] !== raw) return null;
  const lead = raw.length - raw.trimStart().length;
  const afterBullet = raw.slice(lead);
  if (!afterBullet.startsWith("- ") && !afterBullet.startsWith("* ")) return null;
  const rest = afterBullet.slice(2);
  const boxAt = lead + 2 + (rest.length - rest.trimStart().length);
  const box = raw.slice(boxAt, boxAt + 3);
  if (!BOXES.includes(box)) return null;
  const after = raw[boxAt + 3];
  if (after !== undefined && !isBlank(after) && after !== "\r") return null;
  const mark = box === "[ ]" ? "x" : " ";
  lines[line] = raw.slice(0, boxAt + 1) + mark + raw.slice(boxAt + 2);
  return lines.join("\n");
}

/** 그 줄 끝의 글자 위치. 줄이 없으면 내용 끝. */
export function lineEndOffset(content: string, line: number): number {
  const lines = content.split("\n");
  if (line < 0 || line >= lines.length) return content.length;
  let offset = 0;
  for (let i = 0; i < line; i += 1) offset += lines[i].length + 1;
  return offset + withoutCr(lines[line]).length;
}
