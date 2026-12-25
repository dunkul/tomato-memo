<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import { api, NOTE_COLORS, NOTE_COLOR_NAMES, type NoteColor, type UnlistenFn } from "../api";
import { AutoSaver } from "../autosave";
import { lineEndOffset, titleOf, toggleTask } from "../markdown";
import MemoView from "../components/MemoView.vue";

const label = api.currentLabel();

// textarea 값은 Vue가 관리하지 않는다. 처음 한 번만 넣고, 그 뒤로는 읽기만 한다.
const textarea = ref<HTMLTextAreaElement | null>(null);
const color = ref<NoteColor>("yellow");
const pinned = ref(false);
const collapsed = ref(false);
const title = ref("새 메모");
const ready = ref(false);
/** 숨기거나 휴지통으로 보내는 중. 이때는 입력을 막는다. */
const closing = ref(false);
const pickerOpen = ref(false);
const failing = ref(false);
const message = ref<string | null>(null);
/** 쓰는 중이면 textarea, 아니면 꾸민 모양을 보인다. 내용이 공백뿐이면 늘 쓰는 중이다. */
const editing = ref(true);
/** 꾸민 모양에 넘길 내용. textarea에서 읽어 오기만 한다. */
const content = ref("");

let saver: AutoSaver | null = null;
const unlisteners: UnlistenFn[] = [];

function showError(text: string) {
  message.value = text;
}

onMounted(async () => {
  try {
    const view = await api.getNote();
    color.value = view.note.color;
    pinned.value = view.window.alwaysOnTop;
    collapsed.value = view.window.isCollapsed;
    title.value = titleOf(view.note.content);
    content.value = view.note.content;
    editing.value = view.note.content.trim() === "";
    if (textarea.value) {
      textarea.value.value = view.note.content;
      // 포커스를 주면 커서가 있는 곳으로 스크롤된다. 처음부터 보이게 커서를 맨 앞에 둔다.
      textarea.value.setSelectionRange(0, 0);
    }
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
      await api.onFlushRequest(async (requestId) => {
        let ok = true;
        try {
          await saver?.flush();
        } catch {
          ok = false;
        }
        await api.flushDone(requestId, ok).catch(() => {});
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
  if (!collapsed.value && editing.value) textarea.value?.focus();
});

onBeforeUnmount(() => {
  saver?.dispose();
  unlisteners.forEach((off) => off());
  window.removeEventListener("blur", onBlur);
  window.removeEventListener("keydown", onKeyDown, true);
});

function onInput() {
  const value = textarea.value?.value ?? "";
  saver?.update(value);
  content.value = value;
  title.value = titleOf(value);
}

/** 메모 바깥을 누르면 저장하고 꾸민 모양으로 바꾼다. textarea는 없애지 않고 감추기만 한다. */
function onEditorBlur() {
  if (!saver || !textarea.value) return;
  const value = textarea.value.value;
  saver.update(value);
  saver.flush().catch(() => {});
  content.value = value;
  title.value = titleOf(value);
  if (value.trim() !== "") editing.value = false;
}

/** 꾸민 모양에서 누른 줄 끝에 커서를 두고 쓰기로 돌아온다. */
async function startEditing(line: number | null) {
  if (!ready.value || closing.value || !textarea.value) return;
  editing.value = true;
  await nextTick();
  const el = textarea.value;
  const at = line === null ? el.value.length : lineEndOffset(el.value, line);
  el.focus();
  el.setSelectionRange(at, at);
}

/** 꾸민 모양에서 체크 상자를 바꾼다. 쓰는 중이 아니므로 입력 중인 글자를 덮어쓰지 않는다. */
function toggleLine(line: number, raw: string) {
  if (!saver || !ready.value || closing.value || editing.value || !textarea.value) return;
  const next = toggleTask(textarea.value.value, line, raw);
  if (next === null) return;
  textarea.value.value = next;
  content.value = next;
  title.value = titleOf(next);
  saver.update(next);
  saver.flush().catch(() => {});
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
    if (!next && editing.value) textarea.value?.focus();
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
    <header class="header" @mousedown="onHeaderMouseDown" @contextmenu="onHeaderContextMenu">
      <template v-if="!pickerOpen">
        <button class="icon" title="새 메모" aria-label="새 메모" @click="createNote">
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg>
        </button>
        <div class="title">{{ collapsed ? title : "" }}</div>
        <button
          class="icon"
          :class="{ active: pinned }"
          :title="pinned ? '항상 위 끄기' : '항상 위'"
          :aria-label="pinned ? '항상 위 끄기' : '항상 위'"
          :aria-pressed="pinned"
          @click="togglePinned"
        >
          <svg viewBox="0 0 16 16" aria-hidden="true">
            <path d="M6 2.5h4M7 2.5v4L4.5 9h7L9 6.5v-4M8 9v4.5" />
          </svg>
        </button>
        <button class="icon" title="색" aria-label="색" @click="pickerOpen = true">
          <svg viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="4.5" class="swatch-icon" /></svg>
        </button>
        <button
          class="icon"
          :title="collapsed ? '펼치기' : '접기'"
          :aria-label="collapsed ? '펼치기' : '접기'"
          @click="toggleCollapsed"
        >
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3.5 8h9" /></svg>
        </button>
        <button class="icon" title="숨기기" aria-label="숨기기" :disabled="closing" @click="close('hide')">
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
          @click="chooseColor(c)"
        />
        <button class="icon picker-close" title="닫기" aria-label="닫기" @click="pickerOpen = false">
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8" /></svg>
        </button>
      </div>
    </header>
    <main v-show="!collapsed" class="body">
      <textarea
        v-show="editing"
        ref="textarea"
        class="editor"
        spellcheck="false"
        :readonly="!ready || closing"
        aria-label="메모 내용"
        @input="onInput"
        @blur="onEditorBlur"
      />
      <MemoView
        v-if="!editing"
        class="editor"
        :content="content"
        :disabled="!ready || closing"
        @toggle="toggleLine"
        @edit="startEditing"
      />
      <div v-if="failing || message" class="status" role="alert">
        <span>{{ failing ? "저장하지 못했습니다. 다시 시도하는 중입니다." : message }}</span>
        <button v-if="!failing" class="status-close" aria-label="닫기" @click="message = null">닫기</button>
      </div>
    </main>
  </div>
</template>
