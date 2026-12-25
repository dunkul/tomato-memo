<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import { api, type TabsMenuAction, type TabSummary, type UnlistenFn } from "../api";
import { AutoSaver } from "../autosave";
import { lineEndOffset, titleOf, toggleTask } from "../markdown";
import MemoView from "../components/MemoView.vue";

// 탭 창. 모든 메모를 탭으로 보고, 고른 탭의 내용을 아래에서 고친다.
// textarea는 하나만 두고 탭을 바꿀 때 값을 바꿔 넣는다. 바꾸기 전에 지금 탭을 반드시 저장한다.
// 저장 결과로 textarea 값을 바꾸지 않는다. 한글 조합이 깨지기 때문이다.

const LABEL = "tabs";

const tabs = ref<TabSummary[]>([]);
const selectedId = ref<string | null>(null);
const loaded = ref(false);
/** 탭을 바꾸는 중. 이때는 입력을 막는다. 다른 메모에 입력이 섞이지 않게 한다. */
const switching = ref(false);
const failing = ref(false);
const message = ref<string | null>(null);
const textarea = ref<HTMLTextAreaElement | null>(null);
const strip = ref<HTMLElement | null>(null);
/** 쓰는 중이면 textarea, 아니면 꾸민 모양을 보인다. 내용이 공백뿐이면 늘 쓰는 중이다. */
const editing = ref(true);
/** 꾸민 모양에 넘길 지금 탭의 내용. textarea에서 읽어 오기만 한다. */
const content = ref("");

const selected = computed(() => tabs.value.find((t) => t.id === selectedId.value) ?? null);

let saver: AutoSaver | null = null;
let closing = false;
let reloadTimer: number | undefined;
const unlisteners: UnlistenFn[] = [];

// 탭 바꾸기, 새 메모, 삭제, 닫기는 차례로 한다. 빠르게 눌러도 서로 끼어들지 않는다.
let queue: Promise<unknown> = Promise.resolve();
function enqueue(task: () => Promise<unknown>): Promise<void> {
  const run = queue.then(task, task);
  queue = run.catch(() => {});
  return run.then(
    () => {},
    (e) => showError(`${e}`),
  );
}

function showError(text: string) {
  message.value = text;
}

// 입력 잠금. 탭을 누르는 순간 잠그고, 기다리는 전환이 모두 끝나야 푼다.
// 탭 B를 여는 중에 C를 누르면, B가 열린 뒤 C로 바뀌기 전까지 친 글자가 B에 들어가지 않게 한다.
let inputLocks = 0;
function applyLock() {
  const locked = inputLocks > 0;
  switching.value = locked;
  // Vue가 다시 그리기를 기다리지 않고 바로 막는다.
  if (textarea.value) textarea.value.readOnly = locked;
}
function lockInput() {
  inputLocks += 1;
  applyLock();
}
function unlockInput() {
  inputLocks = Math.max(0, inputLocks - 1);
  applyLock();
}
/** 입력을 바로 잠그고 큐에 넣는다. 끝나면 잠금을 하나 푼다. */
function withLock(task: () => Promise<unknown>): Promise<void> {
  lockInput();
  return enqueue(task).finally(unlockInput);
}

/** 지금 탭을 저장한다. 실패하면 false. 저장은 뒤에서 계속 다시 시도한다. */
async function flushCurrent(): Promise<boolean> {
  if (!saver) return true;
  try {
    await saver.flush();
    return true;
  } catch {
    return false;
  }
}

async function reloadTabs() {
  const view = await api.tabsList();
  // 고친 중인 탭의 제목은 화면에서 입력한 것이 더 새롭다.
  const liveTitle = selected.value?.title;
  tabs.value = view.tabs.map((t) =>
    t.id === selectedId.value && liveTitle !== undefined ? { ...t, title: liveTitle } : t,
  );
  loaded.value = true;
  return view;
}

/** 이 탭을 연다. 지금 탭을 저장하지 못하면 바꾸지 않는다. 큐 안에서만 부른다. */
async function openTab(id: string) {
  if (id === selectedId.value && saver) {
    if (editing.value) textarea.value?.focus();
    return;
  }
  // 입력을 먼저 막고 저장한다. 저장한 뒤에 친 글자가 저장되지 않은 채 사라지지 않게 한다.
  lockInput();
  try {
    if (!(await flushCurrent())) {
      showError("지금 메모를 저장하지 못해서 탭을 바꾸지 않았습니다. 다시 시도하는 중입니다.");
      return;
    }
    const note = await api.tabsGetNote(id);
    saver?.dispose();
    saver = new AutoSaver(
      note.content,
      (content) => api.tabsSave(id, content),
      (isFailing) => {
        failing.value = isFailing;
      },
    );
    failing.value = false;
    selectedId.value = id;
    const tab = tabs.value.find((t) => t.id === id);
    if (tab) {
      tab.title = titleOf(note.content);
      tab.color = note.color;
    }
    if (textarea.value) {
      textarea.value.value = note.content;
      textarea.value.setSelectionRange(0, 0);
      textarea.value.scrollTop = 0;
    }
    content.value = note.content;
    editing.value = note.content.trim() === "";
    api.tabsSelect(id).catch(() => {});
  } catch (e) {
    showError(`메모를 불러오지 못했습니다. ${e}`);
  } finally {
    unlockInput();
  }
  await nextTick();
  strip.value?.querySelector<HTMLElement>(`[data-tab-id="${id}"]`)?.scrollIntoView({ inline: "nearest" });
  if (editing.value) textarea.value?.focus();
}

/** 고른 탭이 없어졌으면 다른 탭을 연다. */
async function openFallback(view: { selected: string | null }, nearIndex = 0) {
  if (selectedId.value && tabs.value.some((t) => t.id === selectedId.value)) return;
  saver?.dispose();
  saver = null;
  selectedId.value = null;
  if (textarea.value) textarea.value.value = "";
  content.value = "";
  editing.value = true;
  const next = tabs.value[Math.min(nearIndex, tabs.value.length - 1)]?.id ?? view.selected;
  if (next) await openTab(next);
}

onMounted(async () => {
  try {
    const view = await reloadTabs();
    if (view.selected) await enqueue(() => openTab(view.selected!));
  } catch (e) {
    showError(`메모를 불러오지 못했습니다. ${e}`);
  }

  window.addEventListener("blur", onBlur);
  try {
    unlisteners.push(
      await api.onNotesChanged(() => {
        window.clearTimeout(reloadTimer);
        reloadTimer = window.setTimeout(
          () =>
            void enqueue(async () => {
              const view = await reloadTabs();
              await openFallback(view);
            }),
          150,
        );
      }),
    );
    unlisteners.push(
      await api.onTabsSelect(
        (id) =>
          void withLock(async () => {
            await reloadTabs();
            await openTab(id);
          }),
      ),
    );
    unlisteners.push(await api.onTabsMenu((action) => void withLock(() => onMenu(action))));
    unlisteners.push(
      await api.onFlushRequest(async (requestId) => {
        const ok = await flushCurrent();
        await api.flushDone(requestId, ok).catch(() => {});
      }),
    );
    unlisteners.push(
      await api.onHideRequest((target) => {
        if (target === LABEL) void closeWindow();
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
  if (editing.value) textarea.value?.focus();
});

onBeforeUnmount(() => {
  saver?.dispose();
  unlisteners.forEach((off) => off());
  window.clearTimeout(reloadTimer);
  window.removeEventListener("blur", onBlur);
});

function onInput() {
  if (!saver || switching.value) return;
  const value = textarea.value?.value ?? "";
  saver.update(value);
  content.value = value;
  if (selected.value) selected.value.title = titleOf(value);
}

/** 내용 바깥을 누르면 저장하고 꾸민 모양으로 바꾼다. textarea는 없애지 않고 감추기만 한다. */
function onEditorBlur() {
  if (!textarea.value) return;
  const value = textarea.value.value;
  // 탭을 바꾸는 중에는 textarea와 저장기가 같은 메모를 가리킨다는 보장이 없다. 저장은 전환이 맡는다.
  if (saver && !switching.value) {
    saver.update(value);
    saver.flush().catch(() => {});
  }
  content.value = value;
  if (value.trim() !== "") editing.value = false;
}

/** 꾸민 모양에서 누른 줄 끝에 커서를 두고 쓰기로 돌아온다. */
async function startEditing(line: number | null) {
  if (!saver || switching.value || !textarea.value) return;
  editing.value = true;
  await nextTick();
  const el = textarea.value;
  const at = line === null ? el.value.length : lineEndOffset(el.value, line);
  el.focus();
  el.setSelectionRange(at, at);
}

/**
 * 꾸민 모양에서 체크 상자를 바꾼다. 탭 바꾸기와 같은 큐에서 하고, 그사이 다른 탭으로 갔으면 하지 않는다.
 * 바로 저장해서, 곧이어 탭을 바꿔도 이 메모에 남는다.
 */
function toggleLine(line: number, raw: string) {
  const id = selectedId.value;
  void withLock(async () => {
    if (!saver || id === null || selectedId.value !== id || editing.value || !textarea.value) return;
    const next = toggleTask(textarea.value.value, line, raw);
    if (next === null) return;
    textarea.value.value = next;
    content.value = next;
    if (selected.value) selected.value.title = titleOf(next);
    saver.update(next);
    if (!(await flushCurrent())) showError("체크한 것을 저장하지 못했습니다. 다시 시도하는 중입니다.");
  });
}

function onBlur() {
  saver?.flush().catch(() => {});
}

function selectTab(id: string) {
  void withLock(() => openTab(id));
}

function createTab() {
  void withLock(async () => {
    if (!(await flushCurrent())) {
      showError("지금 메모를 저장하지 못해서 새 메모를 만들지 않았습니다. 다시 시도하는 중입니다.");
      return;
    }
    const id = await api.tabsCreate();
    await reloadTabs();
    await openTab(id);
  });
}

async function trashTab(id: string) {
  const index = tabs.value.findIndex((t) => t.id === id);
  const isCurrent = id === selectedId.value;
  lockInput();
  try {
    if (isCurrent && !(await flushCurrent())) {
      showError("저장하지 못해서 삭제하지 않았습니다. 다시 시도하는 중입니다.");
      return;
    }
    await api.tabsTrash(id);
    if (isCurrent) {
      saver?.dispose();
      saver = null;
      selectedId.value = null;
    }
  } finally {
    unlockInput();
  }
  const view = await reloadTabs();
  await openFallback(view, Math.max(index, 0));
}

async function onMenu(action: TabsMenuAction) {
  if (action.action === "delete") {
    await trashTab(action.id);
  } else if (action.color) {
    await api.tabsSetColor(action.id, action.color);
    const tab = tabs.value.find((t) => t.id === action.id);
    if (tab) tab.color = action.color;
  }
}

function onTabContextMenu(e: MouseEvent, id: string) {
  e.preventDefault();
  api.tabsMenu(id).catch((err) => showError(`메뉴를 열지 못했습니다. ${err}`));
}

/** 좌우 화살표로 탭을 옮긴다. */
function onTabKeyDown(e: KeyboardEvent, index: number) {
  if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
  e.preventDefault();
  const next = tabs.value[index + (e.key === "ArrowRight" ? 1 : -1)];
  if (!next) return;
  strip.value?.querySelector<HTMLElement>(`[data-tab-id="${next.id}"]`)?.focus();
  selectTab(next.id);
}

/** 탭 줄에서 휠을 굴리면 옆으로 넘긴다. */
function onStripWheel(e: WheelEvent) {
  if (!strip.value || Math.abs(e.deltaY) <= Math.abs(e.deltaX)) return;
  strip.value.scrollLeft += e.deltaY;
  e.preventDefault();
}

/** 저장을 마친 뒤 창을 닫는다. 저장에 실패하면 닫지 않는다. */
function closeWindow() {
  if (closing) return;
  closing = true;
  void enqueue(async () => {
    lockInput();
    if (!(await flushCurrent())) {
      closing = false;
      unlockInput();
      showError("저장하지 못해서 창을 닫지 않았습니다. 다시 시도하는 중입니다.");
      return;
    }
    try {
      await api.tabsClose();
    } catch (e) {
      closing = false;
      unlockInput();
      throw e;
    }
  });
}
</script>

<template>
  <div class="tabs-window" :class="selected ? `color-${selected.color}` : ''">
    <div class="strip-row">
      <div ref="strip" class="strip" role="tablist" aria-label="메모" @wheel="onStripWheel">
        <button
          v-for="(tab, index) in tabs"
          :key="tab.id"
          role="tab"
          class="tab"
          :class="[`color-${tab.color}`, { active: tab.id === selectedId }]"
          :data-tab-id="tab.id"
          :aria-selected="tab.id === selectedId"
          :tabindex="tab.id === selectedId ? 0 : -1"
          :title="tab.title"
          @click="selectTab(tab.id)"
          @contextmenu="onTabContextMenu($event, tab.id)"
          @keydown="onTabKeyDown($event, index)"
        >
          {{ tab.title }}
        </button>
      </div>
      <button class="icon new-tab" title="새 메모" aria-label="새 메모" @click="createTab">
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg>
      </button>
    </div>

    <div class="page" role="tabpanel">
      <textarea
        v-show="selected && editing"
        ref="textarea"
        class="page-editor"
        spellcheck="false"
        :aria-label="selected?.title ?? '메모'"
        @input="onInput"
        @blur="onEditorBlur"
      />
      <MemoView
        v-if="selected && !editing"
        class="page-editor"
        :content="content"
        :disabled="switching"
        @toggle="toggleLine"
        @edit="startEditing"
      />
      <div v-if="loaded && !selected" class="empty">
        <p>메모가 없습니다.</p>
        <button class="empty-action" @click="createTab">새 메모</button>
      </div>
    </div>

    <div v-if="message || failing" class="status" role="alert">
      <span>{{ message ?? "저장하지 못했습니다. 다시 시도하는 중입니다." }}</span>
      <button v-if="message" class="status-close" @click="message = null">닫기</button>
    </div>
  </div>
</template>

<style scoped>
.tabs-window {
  display: flex;
  flex-direction: column;
  height: 100%;
  background: var(--paper);
}

.strip-row {
  flex: none;
  display: flex;
  align-items: flex-end;
  gap: 4px;
  padding: 8px 8px 0;
  border-bottom: 1px solid var(--line);
}

.strip {
  flex: 1;
  min-width: 0;
  display: flex;
  gap: 2px;
  overflow-x: auto;
  scrollbar-width: none;
}

/* 탭 위쪽 띠는 그 메모의 머리줄 색이다. 고른 탭은 아래 내용과 이어진다. */
.tab {
  flex: none;
  max-width: 180px;
  height: 32px;
  margin-bottom: -1px;
  padding: 0 12px;
  overflow: hidden;
  border: 1px solid transparent;
  border-top: 3px solid var(--header);
  border-bottom: 0;
  border-radius: 4px 4px 0 0;
  background: transparent;
  color: var(--ink-muted);
  font-size: 13px;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.tab:hover {
  background: var(--shade-hover);
}

.tab:active {
  background: var(--shade-pressed);
}

.tab.active {
  border-color: var(--line);
  border-top-color: var(--header);
  background: var(--bg);
  color: var(--ink);
  font-weight: 600;
}

.tab:focus-visible {
  outline: 2px solid var(--focus);
  outline-offset: -2px;
}

.new-tab {
  margin-bottom: 4px;
}

.page {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  background: var(--bg, var(--paper));
}

.page-editor {
  flex: 1;
  width: 100%;
  min-height: 0;
  margin: 0;
  padding: 12px 16px;
  border: 0;
  outline: none;
  resize: none;
  background: transparent;
  color: var(--ink);
  font: inherit;
  line-height: 1.6;
}

.page-editor::selection {
  background: var(--shade-select);
}

.empty {
  flex: 1;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 12px;
  color: var(--ink-subtle);
}

.empty p {
  margin: 0;
}

.empty-action {
  padding: 4px 12px;
  border: 1px solid var(--line-control);
  border-radius: 5px;
  background: var(--surface);
  color: var(--ink);
}

.empty-action:hover {
  background: var(--surface-pressed);
}

.empty-action:active {
  border-color: var(--line-card-hover);
}

.empty-action:focus-visible {
  outline: 2px solid var(--focus);
  outline-offset: 1px;
}
</style>
