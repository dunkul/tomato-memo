<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { api, NOTE_COLORS, NOTE_COLOR_NAMES, type NoteColor, type UnlistenFn } from "../api";
import { AutoSaver } from "../autosave";
import { answerFlushRequests } from "../flushGuard";
import { titleOf } from "../markdown";
import { createRichEditor, type RichEditor } from "../richEditor";

const label = api.currentLabel();

// 편집기는 쓰는 동안 꾸밈이 바로 보이는 CodeMirror다(richEditor.ts).
// 편집기 내용은 Vue가 관리하지 않는다. 처음 한 번만 넣고, 그 뒤로는 읽기만 한다.
const host = ref<HTMLElement | null>(null);
let editor: RichEditor | null = null;
const color = ref<NoteColor>("yellow");
const pinned = ref(false);
const collapsed = ref(false);
const title = ref("새 메모");
const ready = ref(false);
/** 숨기거나 휴지통으로 보내는 중. 이때는 입력을 막는다. */
const closing = ref(false);
/** 종료나 보기 방식을 바꾸려고 저장을 확인한 뒤. 창이 닫힐 때까지 입력을 막는다(flushGuard.ts). */
const frozen = ref(false);
const pickerOpen = ref(false);
const failing = ref(false);
const message = ref<string | null>(null);

let saver: AutoSaver | null = null;
const unlisteners: UnlistenFn[] = [];

function showError(text: string) {
  message.value = text;
}

// 불러오기 전, 닫는 중, 저장을 확인한 뒤에는 입력을 막는다. 바로 막도록 sync로 둔다.
watch(
  [ready, closing, frozen],
  () => editor?.setLocked(!ready.value || closing.value || frozen.value),
  { flush: "sync" },
);

onMounted(async () => {
  if (host.value) {
    editor = createRichEditor(host.value, { onChange, onBlur });
    editor.setLocked(true);
  }
  try {
    const view = await api.getNote();
    color.value = view.note.color;
    pinned.value = view.window.alwaysOnTop;
    collapsed.value = view.window.isCollapsed;
    title.value = titleOf(view.note.content);
    // 커서는 맨 앞에 둔다. 포커스를 주어도 처음부터 보인다.
    editor?.setDoc(view.note.content);
    saver = new AutoSaver(
      view.note.content,
      (content) => api.saveContent(content),
      (isFailing) => {
        failing.value = isFailing;
      },
    );
    ready.value = true;
  } catch (e) {
    showError(`메모를 불러오지 못했습니다. ${e}`);
  }

  window.addEventListener("blur", onBlur);
  window.addEventListener("keydown", onKeyDown, true);
  try {
    unlisteners.push(
      await api.onHideRequest((target) => {
        if (target === null || target === label) void close("hide");
      }),
    );
    unlisteners.push(
      await api.onDeleteRequest((target) => {
        if (target === label) void close("trash");
      }),
    );
    unlisteners.push(
      await answerFlushRequests({
        endComposition: () => editor?.endComposition() ?? Promise.resolve(),
        flush: () => (saver?.flush() ?? Promise.resolve()).then(
          () => true,
          () => false,
        ),
        lock: () => (frozen.value = true),
        unlock: () => (frozen.value = false),
      }),
    );
  } catch (e) {
    showError(`앱 이벤트를 받을 수 없습니다. ${e}`);
  }

  // 위에서 무엇이 실패해도 창은 보여야 한다.
  try {
    await api.windowReady();
  } catch (e) {
    showError(`창을 띄우지 못했습니다. ${e}`);
  }
  if (!collapsed.value) editor?.focus();
});

onBeforeUnmount(() => {
  // 화면을 다시 불러올 때(개발 중) 쓰던 글자를 저장한다. 이미 하던 저장은 dispose 뒤에도 끝까지 한다.
  saver?.flush().catch(() => {});
  saver?.dispose();
  editor?.destroy();
  unlisteners.forEach((off) => off());
  window.removeEventListener("blur", onBlur);
  window.removeEventListener("keydown", onKeyDown, true);
});

function onChange(value: string) {
  saver?.update(value);
  title.value = titleOf(value);
}

function onBlur() {
  saver?.flush().catch(() => {});
}

function onKeyDown(e: KeyboardEvent) {
  if (e.key === "Escape" && pickerOpen.value) {
    pickerOpen.value = false;
    e.preventDefault();
  }
}

function onHeaderContextMenu(e: MouseEvent) {
  e.preventDefault();
  if (closing.value) return;
  api.showNoteMenu().catch((err) => showError(`메뉴를 열지 못했습니다. ${err}`));
}

function onHeaderMouseDown(e: MouseEvent) {
  if (e.button !== 0) return;
  if ((e.target as HTMLElement).closest("button")) return;
  if (e.detail === 2) {
    void toggleCollapsed();
  } else if (e.detail === 1) {
    void api.startDragging();
  }
}

/** 저장을 마친 뒤 숨기거나 휴지통으로 보낸다. 저장에 실패하면 창을 닫지 않는다. */
async function close(how: "hide" | "trash") {
  if (closing.value) return;
  closing.value = true;
  const what = how === "hide" ? "숨기지" : "삭제하지";
  try {
    await saver?.flush();
  } catch {
    closing.value = false;
    showError(`저장하지 못해서 ${what} 않았습니다. 다시 시도하는 중입니다.`);
    return;
  }
  try {
    await (how === "hide" ? api.hideNote() : api.trashNote());
  } catch (e) {
    closing.value = false;
    showError(`${what} 못했습니다. ${e}`);
  }
}

async function toggleCollapsed() {
  const next = !collapsed.value;
  pickerOpen.value = false;
  try {
    await api.setCollapsed(next);
    collapsed.value = next;
    // 펼친 본문이 보인 뒤에 포커스를 준다. 감춰진 채로는 포커스가 들어가지 않는다.
    if (!next) {
      await nextTick();
      editor?.focus();
    }
  } catch (e) {
    showError(`접기를 바꾸지 못했습니다. ${e}`);
  }
}

async function togglePinned() {
  const next = !pinned.value;
  try {
    await api.setAlwaysOnTop(next);
    pinned.value = next;
  } catch (e) {
    showError(`항상 위를 바꾸지 못했습니다. ${e}`);
  }
}

async function chooseColor(next: NoteColor) {
  pickerOpen.value = false;
  if (next === color.value) return;
  try {
    await api.setColor(next);
    color.value = next;
  } catch (e) {
    showError(`색을 바꾸지 못했습니다. ${e}`);
  }
}

async function createNote() {
  try {
    await api.createNoteNear();
  } catch (e) {
    showError(`새 메모를 만들지 못했습니다. ${e}`);
  }
}
</script>

<template>
  <div class="note" :class="[`color-${color}`, { collapsed }]">
    <!-- 머리줄 단추는 눌러도 포커스를 가져가지 않는다. 누른 뒤에도 쓰던 자리에서 계속 쓴다. -->
    <header class="header" @mousedown="onHeaderMouseDown" @contextmenu="onHeaderContextMenu">
      <template v-if="!pickerOpen">
        <button class="icon" title="새 메모" aria-label="새 메모" @mousedown.prevent @click="createNote">
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg>
        </button>
        <div class="title">{{ collapsed ? title : "" }}</div>
        <button
          class="icon"
          :class="{ active: pinned }"
          :title="pinned ? '항상 위 끄기' : '항상 위'"
          :aria-label="pinned ? '항상 위 끄기' : '항상 위'"
          :aria-pressed="pinned"
          @mousedown.prevent
          @click="togglePinned"
        >
          <svg viewBox="0 0 16 16" aria-hidden="true">
            <path d="M6 2.5h4M7 2.5v4L4.5 9h7L9 6.5v-4M8 9v4.5" />
          </svg>
        </button>
        <button class="icon" title="색" aria-label="색" @mousedown.prevent @click="pickerOpen = true">
          <svg viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="4.5" class="swatch-icon" /></svg>
        </button>
        <button
          class="icon"
          :title="collapsed ? '펼치기' : '접기'"
          :aria-label="collapsed ? '펼치기' : '접기'"
          @mousedown.prevent
          @click="toggleCollapsed"
        >
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3.5 8h9" /></svg>
        </button>
        <button class="icon" title="숨기기" aria-label="숨기기" :disabled="closing" @mousedown.prevent @click="close('hide')">
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8" /></svg>
        </button>
      </template>
      <div v-else class="picker" role="radiogroup" aria-label="색">
        <button
          v-for="c in NOTE_COLORS"
          :key="c"
          class="swatch"
          :class="[`color-${c}`, { selected: c === color }]"
          role="radio"
          :aria-checked="c === color"
          :title="NOTE_COLOR_NAMES[c]"
          :aria-label="NOTE_COLOR_NAMES[c]"
          @mousedown.prevent
          @click="chooseColor(c)"
        />
        <button class="icon picker-close" title="닫기" aria-label="닫기" @mousedown.prevent @click="pickerOpen = false">
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8" /></svg>
        </button>
      </div>
    </header>
    <main v-show="!collapsed" class="body">
      <div ref="host" class="editor" />
      <div v-if="failing || message" class="status" role="alert">
        <span>{{ failing ? "저장하지 못했습니다. 다시 시도하는 중입니다." : message }}</span>
        <button v-if="!failing" class="status-close" aria-label="닫기" @click="message = null">닫기</button>
      </div>
    </main>
  </div>
</template>
