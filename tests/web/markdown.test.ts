// 줄 앞 표시를 읽는 순수 함수 테스트. `npm run test:web`으로 돌린다.
import { test } from "node:test";
import assert from "node:assert/strict";
import { lineMarker, plainLine, replaceMarker, titleOf } from "../../src/markdown.ts";

test("줄 앞 표시의 자리를 찾는다", () => {
  assert.deepEqual(lineMarker("# 오늘"), { kind: "heading", from: 0, to: 2, level: 1 });
  assert.deepEqual(lineMarker("## 제목"), { kind: "heading", from: 0, to: 3, level: 2 });
  assert.deepEqual(lineMarker("  - [x]  달걀"), { kind: "task", from: 2, to: 9, checked: true, boxAt: 4 });
  assert.deepEqual(lineMarker("- [ ]"), { kind: "task", from: 0, to: 5, checked: false, boxAt: 2 });
  assert.deepEqual(lineMarker("\t* [X] 끝"), { kind: "task", from: 1, to: 7, checked: true, boxAt: 3 });
  assert.deepEqual(lineMarker("* 빵\r"), { kind: "bullet", from: 0, to: 2 });
  assert.deepEqual(lineMarker("-   여러 칸"), { kind: "bullet", from: 0, to: 4 });
  assert.deepEqual(lineMarker(" -"), { kind: "bullet", from: 1, to: 2 });
});

test("표시처럼 보여도 규칙에 맞지 않으면 꾸미지 않는다", () => {
  assert.equal(lineMarker("그냥 글"), null);
  assert.equal(lineMarker(""), null);
  assert.equal(lineMarker("#해시태그"), null);
  assert.equal(lineMarker("#### 넷"), null);
  assert.equal(lineMarker("-붙여 씀"), null);
  assert.equal(lineMarker("1. 번호"), null);
  assert.equal(lineMarker("- [x]붙음")?.kind, "bullet");
  assert.equal(lineMarker("- [y] 아님")?.kind, "bullet");
});

test("표시 자리 뒤의 글자는 plainLine과 같다", () => {
  for (const raw of ["# 오늘", "- [ ] 우유", "\t* [X] 끝", "-   여러 칸", "### ", "  - [x]  달걀  "]) {
    const marker = lineMarker(raw);
    assert.ok(marker, raw);
    assert.equal(raw.slice(marker.to).trim(), plainLine(raw), raw);
  }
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

test("슬래시 메뉴는 줄의 표시만 바꾸고 글자는 그대로 둔다", () => {
  assert.deepEqual(replaceMarker("", 0, "- [ ] "), { line: "- [ ] ", caret: 6 });
  assert.deepEqual(replaceMarker("장보기 ", 4, "# "), { line: "# 장보기 ", caret: 6 });
  assert.deepEqual(replaceMarker("  - 우유", 4, "- [ ] "), { line: "  - [ ] 우유", caret: 8 });
  assert.deepEqual(replaceMarker("## 제목", 3, "- "), { line: "- 제목", caret: 2 });
  assert.deepEqual(replaceMarker("- [x] 끝\r", 6, "### "), { line: "### 끝\r", caret: 4 });
  // 커서가 표시 안에 있었으면 글자 맨 앞으로 간다.
  assert.deepEqual(replaceMarker("- [ ] 일", 2, "# "), { line: "# 일", caret: 2 });
});
