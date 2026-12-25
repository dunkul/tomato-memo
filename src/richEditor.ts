// 쓰는 동안 꾸밈이 바로 보이는 편집기(기획서 3.1.1, CodeMirror 6). 포스트잇과 탭 창이 같이 쓴다.
// 메모 글자를 그대로 편집하고, 줄 앞의 표시만 체크 상자나 점으로 바꿔 보인다. 글자를 다른 형식으로
// 바꿨다 되돌리지 않으므로 메모를 열기만 해서 내용이 달라지는 일이 없다.
// 표시를 읽는 규칙은 markdown.ts(=Rust plain_line)와 같다.

import { EditorState, RangeSetBuilder, type Extension } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  ViewPlugin,
  type ViewUpdate,
  WidgetType,
  keymap,
} from "@codemirror/view";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { autocompletion, type Completion, type CompletionContext, type CompletionResult } from "@codemirror/autocomplete";
import { lineMarker, replaceMarker } from "./markdown";

export interface RichEditor {
  getDoc(): string;
  /** 다른 메모로 바꾼다. 되돌리기 기록도 비워서 앞 메모의 글자가 돌아오지 않게 한다. */
  setDoc(content: string): void;
  /** 잠그면 입력과 체크를 받지 않는다. 탭을 바꾸는 동안 쓴다. */
  setLocked(locked: boolean): void;
  focus(): void;
  /** 한글 조합 중이면 조합을 마치고, 마친 글자가 내용에 들어갈 때까지 기다린다. */
  endComposition(): Promise<void>;
  destroy(): void;
}

export interface RichEditorOptions {
  /** 사용자가 내용을 바꿨을 때. 다른 메모로 바꿀 때(setDoc)는 부르지 않는다. */
  onChange(content: string): void;
  onBlur(): void;
}

/** 이 줄의 체크 상자를 바꾼다. */
function toggleTaskAt(view: EditorView, pos: number): void {
  if (view.state.readOnly) return;
  const line = view.state.doc.lineAt(pos);
  const marker = lineMarker(line.text);
  if (marker?.kind !== "task") return;
  const at = line.from + marker.boxAt + 1;
  view.dispatch({ changes: { from: at, to: at + 1, insert: marker.checked ? " " : "x" }, userEvent: "input.toggle" });
}

class CheckboxWidget extends WidgetType {
  checked: boolean;

  constructor(checked: boolean) {
    super();
    this.checked = checked;
  }

  eq(other: CheckboxWidget): boolean {
    return other.checked === this.checked;
  }

  toDOM(view: EditorView): HTMLElement {
    const box = document.createElement("input");
    box.type = "checkbox";
    box.className = "cm-task-box";
    box.checked = this.checked;
    box.tabIndex = -1;
    box.setAttribute("aria-label", this.checked ? "끝낸 할 일" : "할 일");
    // 누를 때 커서와 포커스가 움직이지 않게 한다. 체크 표시는 내용이 바뀐 뒤 다시 그려서 바꾼다.
    box.addEventListener("mousedown", (e) => e.preventDefault());
    box.addEventListener("click", (e) => {
      e.preventDefault();
      toggleTaskAt(view, view.posAtDOM(box));
    });
    return box;
  }

  ignoreEvent(): boolean {
    return true;
  }
}

class BulletWidget extends WidgetType {
  eq(): boolean {
    return true;
  }

  toDOM(): HTMLElement {
    const dot = document.createElement("span");
    dot.className = "cm-bullet";
    dot.textContent = "•";
    return dot;
  }
}

const bullet = Decoration.replace({ widget: new BulletWidget() });
const checked = Decoration.replace({ widget: new CheckboxWidget(true) });
const unchecked = Decoration.replace({ widget: new CheckboxWidget(false) });
const hidden = Decoration.replace({});
const done = Decoration.mark({ class: "cm-task-done" });
const headingLine = [1, 2, 3].map((level) => Decoration.line({ class: `cm-heading cm-h${level}` }));

/** 보이는 줄마다 표시를 꾸민다. 커서가 표시 안에 있으면 그 표시는 글자 그대로 보여서 고칠 수 있다. */
const markdownLook = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet = Decoration.none;
    atomic: DecorationSet = Decoration.none;

    constructor(view: EditorView) {
      this.compute(view);
    }

    update(update: ViewUpdate) {
      if (update.docChanged || update.selectionSet || update.viewportChanged || update.focusChanged) {
        this.compute(update.view);
      }
    }

    compute(view: EditorView) {
      const looks = new RangeSetBuilder<Decoration>();
      const atomic = new RangeSetBuilder<Decoration>();
      const sel = view.state.selection.main;
      const { doc } = view.state;
      for (const { from, to } of view.visibleRanges) {
        for (let pos = from; pos <= to; ) {
          const line = doc.lineAt(pos);
          const marker = lineMarker(line.text);
          if (marker) {
            const start = line.from + marker.from;
            const end = line.from + marker.to;
            const touching = view.hasFocus && sel.from < end && sel.to > start;
            if (marker.kind === "heading") looks.add(line.from, line.from, headingLine[marker.level - 1]);
            if (!touching) {
              const look =
                marker.kind === "heading" ? hidden : marker.kind === "bullet" ? bullet : marker.checked ? checked : unchecked;
              looks.add(start, end, look);
              atomic.add(start, end, look);
            }
            const textEnd = line.from + line.text.replace(/\r$/, "").length;
            if (marker.kind === "task" && marker.checked && textEnd > end) looks.add(end, textEnd, done);
          }
          pos = line.to + 1;
        }
      }
      this.decorations = looks.finish();
      this.atomic = atomic.finish();
    }
  },
  {
    decorations: (plugin) => plugin.decorations,
    provide: (plugin) => EditorView.atomicRanges.of((view) => view.plugin(plugin)?.atomic ?? Decoration.none),
  },
);

/** 커서가 표시 바로 뒤에 있는 목록 줄. 한글 조합 중이거나 여러 곳을 골랐으면 null. */
function listLineAtCursor(view: EditorView) {
  if (view.composing || view.state.readOnly) return null;
  const sel = view.state.selection;
  if (sel.ranges.length !== 1 || !sel.main.empty) return null;
  const line = view.state.doc.lineAt(sel.main.head);
  const marker = lineMarker(line.text);
  if (!marker) return null;
  return { line, marker, head: sel.main.head };
}

/** 목록 줄에서 Enter: 다음 줄에 같은 표시를 붙인다. 빈 항목이면 표시를 지워 목록을 끝낸다. */
function continueList(view: EditorView): boolean {
  const at = listLineAtCursor(view);
  if (!at || at.marker.kind === "heading" || at.head < at.line.from + at.marker.to) return false;
  const { line, marker } = at;
  if (line.text.slice(marker.to).trim() === "") {
    view.dispatch({ changes: { from: line.from, to: line.to, insert: "" }, userEvent: "delete" });
    return true;
  }
  const indent = line.text.slice(0, marker.from);
  const prefix = `${indent}${line.text[marker.from]} ${marker.kind === "task" ? "[ ] " : ""}`;
  view.dispatch(view.state.replaceSelection(`\n${prefix}`), { scrollIntoView: true, userEvent: "input" });
  return true;
}

/** 글자 맨 앞에서 Backspace: 줄 앞의 표시를 지운다. */
function removeMarker(view: EditorView): boolean {
  const at = listLineAtCursor(view);
  if (!at || at.head !== at.line.from + at.marker.to) return false;
  view.dispatch({
    changes: { from: at.line.from + at.marker.from, to: at.line.from + at.marker.to, insert: "" },
    userEvent: "delete",
  });
  return true;
}

// 슬래시 메뉴. 줄 맨 앞이나 공백 뒤에서 /를 치면 뜬다. 고르면 /와 이어 친 글자를 지우고 줄 앞 표시를 넣는다.
// 고르지 않으면 아무것도 바꾸지 않는다.
const SLASH_ITEMS: { label: string; prefix: string }[] = [
  { label: "할 일", prefix: "- [ ] " },
  { label: "점 목록", prefix: "- " },
  { label: "제목 1", prefix: "# " },
  { label: "제목 2", prefix: "## " },
  { label: "제목 3", prefix: "### " },
];

/** /와 이어 친 글자(slashAt부터 to까지)를 지우고, 그 줄 앞 표시를 prefix로 바꾼다. */
function applySlash(view: EditorView, prefix: string, slashAt: number, to: number): void {
  const line = view.state.doc.lineAt(slashAt);
  const text = line.text.slice(0, slashAt - line.from) + line.text.slice(to - line.from);
  const next = replaceMarker(text, slashAt - line.from, prefix);
  view.dispatch({
    changes: { from: line.from, to: line.to, insert: next.line },
    selection: { anchor: line.from + next.caret },
    userEvent: "input.complete",
  });
}

const slashOptions: Completion[] = SLASH_ITEMS.map((item, index) => ({
  label: item.label,
  detail: item.prefix.trim(),
  // 가나다순이 아니라 위에 적은 순서로 보인다.
  boost: SLASH_ITEMS.length - index,
  apply: (view, _completion, from, to) => applySlash(view, item.prefix, from - 1, to),
}));

function slashSource(context: CompletionContext): CompletionResult | null {
  const line = context.state.doc.lineAt(context.pos);
  const before = line.text.slice(0, context.pos - line.from);
  const match = /(^|\s)\/([^\s/]*)$/.exec(before);
  if (!match) return null;
  // from은 / 바로 뒤다. 이어 친 글자로 메뉴를 좁힌다.
  const from = line.from + match.index + match[1].length + 1;
  return { from, options: slashOptions, validFor: /^[^\s/]*$/ };
}

const slashMenu = autocompletion({
  override: [slashSource],
  icons: false,
  // 맞는 항목이 없으면 닫힌다. 그때 Enter는 줄바꿈이다.
  closeOnBlur: true,
  tooltipClass: () => "slash-menu",
});

const theme = EditorView.theme({
  "&": { height: "100%", background: "transparent", color: "var(--ink)" },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "inherit", lineHeight: "var(--editor-leading, 1.6)", overflowX: "hidden" },
  ".cm-content": { padding: "var(--editor-pad, 12px 16px)", caretColor: "var(--ink)" },
  ".cm-line": { padding: "0" },
  ".cm-content ::selection": { background: "var(--shade-select)" },
  ".cm-heading": { fontWeight: "700" },
  ".cm-h1": { fontSize: "1.2em" },
  ".cm-h2": { fontSize: "1.1em" },
  ".cm-task-box": {
    width: "1em",
    height: "1em",
    margin: "0 0.4em 0 0",
    verticalAlign: "-0.12em",
    accentColor: "var(--ink-muted)",
    cursor: "pointer",
  },
  ".cm-bullet": { display: "inline-block", width: "1.2em", color: "var(--ink-muted)" },
  ".cm-task-done": { color: "var(--ink-subtle)", textDecoration: "line-through" },
  ".cm-tooltip.slash-menu": {
    border: "1px solid var(--line-control)",
    borderRadius: "6px",
    background: "var(--surface)",
    color: "var(--ink)",
    boxShadow: "0 4px 12px var(--shade-line)",
    overflow: "hidden",
  },
  ".cm-tooltip.slash-menu > ul": { fontFamily: "var(--font-ui)", maxHeight: "12em", minWidth: "9em" },
  ".cm-tooltip.slash-menu > ul > li": { display: "flex", alignItems: "baseline", gap: "1em", padding: "3px 10px" },
  ".cm-tooltip.slash-menu > ul > li[aria-selected]": { background: "var(--shade-hover)", color: "var(--ink)" },
  ".cm-tooltip.slash-menu .cm-completionLabel": { flex: "1" },
  ".cm-tooltip.slash-menu .cm-completionMatchedText": { textDecoration: "none", fontWeight: "700" },
  ".cm-tooltip.slash-menu .cm-completionDetail": { marginLeft: "0", fontStyle: "normal", color: "var(--ink-subtle)" },
});

export function createRichEditor(parent: HTMLElement, options: RichEditorOptions): RichEditor {
  let locked = false;

  const extensions: Extension[] = [
    // 줄바꿈은 \n만 나눈다. \r\n을 \n으로 바꿔 저장하지 않게 한다.
    EditorState.lineSeparator.of("\n"),
    // 잠긴 동안은 입력도 체크도 받지 않는다. 다른 메모에 글자가 섞이지 않게 한다.
    EditorState.transactionFilter.of((tr) => (locked && tr.docChanged ? [] : tr)),
    history(),
    keymap.of([
      { key: "Enter", run: continueList },
      { key: "Backspace", run: removeMarker },
      ...historyKeymap,
      ...defaultKeymap,
    ]),
    EditorView.lineWrapping,
    EditorView.contentAttributes.of({ "aria-label": "메모 내용", spellcheck: "false" }),
    EditorView.updateListener.of((update) => {
      if (update.docChanged) options.onChange(update.state.doc.toString());
    }),
    EditorView.domEventHandlers({ blur: () => options.onBlur() }),
    markdownLook,
    slashMenu,
    theme,
  ];

  const view = new EditorView({ parent, state: EditorState.create({ doc: "", extensions }) });

  return {
    getDoc: () => view.state.doc.toString(),
    setDoc(content: string) {
      view.setState(EditorState.create({ doc: content, extensions }));
      view.scrollDOM.scrollTop = 0;
    },
    setLocked(next: boolean) {
      locked = next;
    },
    focus: () => view.focus(),
    endComposition() {
      if (!view.composing) return Promise.resolve();
      // 포커스를 빼면 입력기가 조합 중인 글자를 확정한다.
      view.contentDOM.blur();
      return new Promise<void>((resolve) => {
        let tries = 0;
        const check = () => (!view.composing || ++tries > 30 ? resolve() : window.setTimeout(check, 10));
        check();
      });
    },
    destroy: () => view.destroy(),
  };
}
