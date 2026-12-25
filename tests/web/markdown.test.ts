// 꾸며 보이기 순수 함수 테스트. `npm run test:web`으로 돌린다.
import { test } from "node:test";
import assert from "node:assert/strict";
import { lineEndOffset, parseLines, plainLine, titleOf, toggleTask } from "../../src/markdown.ts";

test("줄 앞의 표시를 읽는다", () => {
  const lines = parseLines("# 오늘\n- [ ] 우유\n  - [x] 달걀\n* 빵\n그냥 글\n\n#해시태그\n#### 넷");
  assert.deepEqual(
    lines.map((l) => [l.kind, l.text]),
    [
      ["heading", "오늘"],
      ["task", "우유"],
      ["task", "달걀"],
      ["bullet", "빵"],
      ["text", "그냥 글"],
      ["text", ""],
      ["text", "#해시태그"],
      ["text", "#### 넷"],
    ],
  );
  const egg = lines[2];
  assert.equal(egg.kind === "task" && egg.checked && egg.indent, 1);
  const milk = lines[1];
  assert.equal(milk.kind === "task" && milk.checked, false);
});

test("표시가 없는 줄은 앞 공백과 줄바꿈 글자 말고는 그대로다", () => {
  const lines = parseLines("  들여 쓴 글\r\n끝");
  assert.equal(lines[0].text, "  들여 쓴 글");
  assert.equal(lines[0].raw, "  들여 쓴 글\r");
});

test("표시처럼 보여도 규칙에 맞지 않으면 꾸미지 않는다", () => {
  assert.equal(parseLines("-붙여 씀")[0].kind, "text");
  assert.equal(parseLines("- [x]붙음")[0].kind, "bullet");
  assert.equal(parseLines("- [y] 아님")[0].kind, "bullet");
  assert.equal(parseLines("1. 번호")[0].kind, "text");
});

test("제목은 Rust title_of와 같은 규칙이다", () => {
  // src-tauri/src/db.rs의 title_and_preview_drop_line_markers와 같은 예다.
  assert.equal(titleOf("# 오늘 할 일\n- [ ] 우유"), "오늘 할 일");
  assert.equal(titleOf("- [ ]\n- [x] 은행 가기"), "은행 가기");
  assert.equal(titleOf("  * 점 목록"), "점 목록");
  assert.equal(titleOf("#\n#해시태그"), "#해시태그");
  assert.equal(titleOf("#### 네 개"), "#### 네 개");
  assert.equal(titleOf("-붙여 쓴 줄"), "-붙여 쓴 줄");
  assert.equal(titleOf("- [y] 아님"), "[y] 아님");
  assert.equal(titleOf("- [x]붙음"), "[x]붙음");
  assert.equal(titleOf("- \n- [ ] "), "새 메모");
  assert.equal(titleOf(""), "새 메모");
  assert.equal(titleOf("\n  장보기  \r\n우유"), "장보기");
  assert.equal(plainLine("  - [X] 끝  "), "끝");
});

test("체크 상자는 상자 안 글자 하나만 바꾼다", () => {
  const content = "할 일\r\n  - [ ]  우유\r\n* [X] 달걀";
  const lines = parseLines(content);
  const on = toggleTask(content, 1, lines[1].raw);
  assert.equal(on, "할 일\r\n  - [x]  우유\r\n* [X] 달걀");
  const off = toggleTask(content, 2, lines[2].raw);
  assert.equal(off, "할 일\r\n  - [ ]  우유\r\n* [ ] 달걀");
  assert.equal(toggleTask("- [ ]", 0, "- [ ]"), "- [x]");
});

test("그사이 바뀐 줄이나 체크 상자가 아닌 줄은 바꾸지 않는다", () => {
  assert.equal(toggleTask("- [ ] 우유 사기", 0, "- [ ] 우유"), null);
  assert.equal(toggleTask("- 우유", 0, "- 우유"), null);
  assert.equal(toggleTask("- [ ]붙음", 0, "- [ ]붙음"), null);
  assert.equal(toggleTask("한 줄", 3, "한 줄"), null);
});

test("줄 끝 위치를 찾는다", () => {
  const content = "첫 줄\r\n둘\n\n넷";
  assert.equal(lineEndOffset(content, 0), 3);
  assert.equal(lineEndOffset(content, 1), 6);
  assert.equal(lineEndOffset(content, 2), 7);
  assert.equal(lineEndOffset(content, 3), 9);
  assert.equal(lineEndOffset(content, 9), content.length);
});
