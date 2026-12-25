<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref, shallowRef } from "vue";
import { api, type NoteSummary, type UnlistenFn } from "../api";

// 목록에서는 메모를 편집하지 않는다. 편집은 메모 창 한 곳에서만 한다.

type Tab = "notes" | "trash";

const tab = ref<Tab>("notes");
const query = ref("");
// 목록은 통째로 바꾸기만 한다. 항목마다 반응형으로 감싸지 않아서 다시 불러올 때 가볍다.
const items = shallowRef<NoteSummary[]>([]);
const loaded = ref(false);
const message = ref<string | null>(null);
const busyId = ref<string | null>(null);
const search = ref<HTMLInputElement | null>(null);

let requestSeq = 0;
let searchTimer: number | undefined;
let reloadTimer: number | undefined;
let unlisten: UnlistenFn | null = null;

async function load() {
  const seq = ++requestSeq;
  try {
    const result = await api.listNotes(query.value, tab.value === "trash");
    // 늦게 도착한 이전 검색 결과로 덮어쓰지 않는다.
    if (seq !== requestSeq) return;
    items.value = result;
    loaded.value = true;
  } catch (e) {
    if (seq === requestSeq) message.value = `목록을 불러오지 못했습니다. ${e}`;
  }
}

function scheduleReload(delay: number) {
  window.clearTimeout(reloadTimer);
  reloadTimer = window.setTimeout(() => void load(), delay);
}

onMounted(async () => {
  await load();
  try {
    unlisten = await api.onNotesChanged(() => scheduleReload(150));
  } catch (e) {
    message.value = `메모가 바뀌어도 목록에 반영되지 않습니다. ${e}`;
  }
  await api.windowReady().catch(() => {});
  await nextTick();
  search.value?.focus();
});

onBeforeUnmount(() => {
  unlisten?.();
  window.clearTimeout(searchTimer);
  window.clearTimeout(reloadTimer);
});

function onSearchInput(e: Event) {
  // 검색란 값을 화면에서 다시 넣지 않는다. 한글 조합 중에도 입력한 대로 찾는다.
  query.value = (e.target as HTMLInputElement).value;
  window.clearTimeout(searchTimer);
  searchTimer = window.setTimeout(() => void load(), 120);
}

function clearSearch() {
  if (search.value) search.value.value = "";
  query.value = "";
  void load();
  search.value?.focus();
}

function switchTab(next: Tab) {
  if (tab.value === next) return;
  tab.value = next;
  loaded.value = false;
  items.value = [];
  void load();
}

async function openNote(id: string) {
  try {
    await api.openNote(id);
  } catch (e) {
    message.value = `메모를 띄우지 못했습니다. ${e}`;
  }
}

async function restore(id: string) {
  busyId.value = id;
  try {
    await api.restoreNote(id);
  } catch (e) {
    message.value = `복원하지 못했습니다. ${e}`;
  } finally {
    busyId.value = null;
  }
}

async function purge(id: string) {
  busyId.value = id;
  try {
    await api.purgeNote(id);
  } catch (e) {
    message.value = `영구 삭제하지 못했습니다. ${e}`;
  } finally {
    busyId.value = null;
  }
}

const timeFormat = new Intl.DateTimeFormat("ko-KR", { hour: "numeric", minute: "2-digit" });
const dayFormat = new Intl.DateTimeFormat("ko-KR", { month: "long", day: "numeric" });
const fullFormat = new Intl.DateTimeFormat("ko-KR", { year: "numeric", month: "numeric", day: "numeric" });

function formatDate(ms: number): string {
  const date = new Date(ms);
  const now = new Date();
  if (date.toDateString() === now.toDateString()) return timeFormat.format(date);
  if (date.getFullYear() === now.getFullYear()) return dayFormat.format(date);
  return fullFormat.format(date);
}

function emptyText(): string {
  if (query.value.trim()) return "검색 결과가 없습니다.";
  return tab.value === "trash" ? "휴지통이 비어 있습니다." : "메모가 없습니다.";
}
</script>

<template>
  <div class="list">
    <nav class="tabs" role="tablist">
      <button
        role="tab"
        class="tab"
        :class="{ active: tab === 'notes' }"
        :aria-selected="tab === 'notes'"
        @click="switchTab('notes')"
      >
        메모
      </button>
      <button
        role="tab"
        class="tab"
        :class="{ active: tab === 'trash' }"
        :aria-selected="tab === 'trash'"
        @click="switchTab('trash')"
      >
        휴지통
      </button>
    </nav>

    <div class="search">
      <input
        ref="search"
        type="search"
        class="search-input"
        placeholder="제목과 내용에서 찾기"
        aria-label="검색"
        spellcheck="false"
        @input="onSearchInput"
        @keydown.esc="query && clearSearch()"
      />
      <button v-if="query" class="search-clear" aria-label="검색어 지우기" title="검색어 지우기" @click="clearSearch">
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8" /></svg>
      </button>
    </div>

    <div v-if="message" class="message" role="alert">
      <span>{{ message }}</span>
      <button class="message-close" @click="message = null">닫기</button>
    </div>

    <ul v-if="items.length" class="items">
      <li v-for="item in items" :key="item.id" class="item" :class="`color-${item.color}`">
        <button v-if="tab === 'notes'" class="item-main" @click="openNote(item.id)">
          <span class="item-color" aria-hidden="true" />
          <span class="item-text">
            <span class="item-title">{{ item.title }}</span>
            <span v-if="item.preview" class="item-preview">{{ item.preview }}</span>
          </span>
          <span class="item-meta">
            <span class="item-date">{{ formatDate(item.updatedAt) }}</span>
            <span v-if="!item.isVisible" class="item-badge">숨김</span>
          </span>
        </button>
        <div v-else class="item-main trashed">
          <span class="item-color" aria-hidden="true" />
          <span class="item-text">
            <span class="item-title">{{ item.title }}</span>
            <span v-if="item.preview" class="item-preview">{{ item.preview }}</span>
            <span class="item-actions">
              <button class="action" :disabled="busyId === item.id" @click="restore(item.id)">복원</button>
              <button class="action danger" :disabled="busyId === item.id" @click="purge(item.id)">
                영구 삭제
              </button>
            </span>
          </span>
          <span class="item-meta">
            <span class="item-date">{{ formatDate(item.deletedAt ?? item.updatedAt) }} 삭제</span>
          </span>
        </div>
      </li>
    </ul>
    <p v-else-if="loaded" class="empty">{{ emptyText() }}</p>

    <footer v-if="tab === 'trash'" class="footer">휴지통의 메모는 30일이 지나면 자동으로 지워집니다.</footer>
  </div>
</template>

<style scoped>
.list {
  display: flex;
  flex-direction: column;
  height: 100%;
  background: var(--paper);
}

.tabs {
  flex: none;
  display: flex;
  gap: 4px;
  padding: 8px 10px 0;
  border-bottom: 1px solid var(--line);
}

.tab {
  padding: 6px 12px;
  border: 0;
  border-bottom: 2px solid transparent;
  background: transparent;
  color: var(--ink-muted);
  font-weight: 600;
}

.tab.active {
  color: var(--ink);
  border-bottom-color: var(--tab-mark);
}

.tab:active {
  color: var(--ink);
}

.tab:focus-visible {
  outline: 2px solid var(--focus);
  outline-offset: -2px;
}

.search {
  flex: none;
  position: relative;
  padding: 10px;
}

.search-input {
  width: 100%;
  height: 32px;
  padding: 0 32px 0 10px;
  border: 1px solid var(--field-edge);
  border-radius: 6px;
  background: var(--surface);
  color: inherit;
  font: inherit;
}

/* 테두리는 그대로 두고 바깥 테두리선으로 포커스를 보인다. */
.search-input:focus-visible {
  outline: 2px solid var(--focus);
  outline-offset: 1px;
}

.search-input::-webkit-search-cancel-button {
  display: none;
}

.search-clear {
  position: absolute;
  top: 14px;
  right: 14px;
  display: grid;
  place-items: center;
  width: 24px;
  height: 24px;
  padding: 0;
  border: 0;
  border-radius: 4px;
  background: transparent;
  opacity: 0.55;
}

.search-clear:hover {
  opacity: 1;
  background: var(--shade-hover);
}

.search-clear:active {
  background: var(--shade-pressed);
}

.search-clear:focus-visible {
  opacity: 1;
  outline: 2px solid var(--focus);
  outline-offset: -1px;
}

.search-clear svg {
  width: 14px;
  height: 14px;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.6;
  stroke-linecap: round;
}

.message {
  flex: none;
  display: flex;
  align-items: center;
  gap: 8px;
  margin: 0 10px 8px;
  padding: 6px 10px;
  border-radius: 6px;
  background: var(--error-bg);
  color: var(--error-ink);
  font-size: 12px;
}

.message span {
  flex: 1;
}

.message-close {
  border: 0;
  background: transparent;
  text-decoration: underline;
  font-size: 12px;
}

.message-close:focus-visible {
  outline: 2px solid var(--error-ink);
  outline-offset: 1px;
}

.items {
  flex: 1;
  min-height: 0;
  margin: 0;
  padding: 0 10px 10px;
  overflow-y: auto;
  list-style: none;
}

.item + .item {
  margin-top: 6px;
}

.item-main {
  display: flex;
  align-items: stretch;
  gap: 10px;
  width: 100%;
  padding: 8px 10px 8px 8px;
  border: 1px solid var(--line-card);
  border-radius: 8px;
  background: var(--surface);
  text-align: left;
}

button.item-main:hover {
  border-color: var(--line-card-hover);
  background: var(--surface-hover);
}

button.item-main:active {
  background: var(--surface-pressed);
}

button.item-main:focus-visible {
  outline: 2px solid var(--focus);
  outline-offset: 1px;
}

.item-color {
  flex: none;
  width: 6px;
  border-radius: 3px;
  background: var(--header);
}

.item-text {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.item-title {
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
  font-weight: 600;
}

.item-preview {
  display: -webkit-box;
  overflow: hidden;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  color: var(--ink-muted);
  font-size: 12.5px;
  line-height: 1.45;
  word-break: break-all;
}

.item-meta {
  flex: none;
  display: flex;
  flex-direction: column;
  align-items: flex-end;
  gap: 4px;
  color: var(--ink-subtle);
  font-size: 12px;
}

.item-badge {
  padding: 0 6px;
  border-radius: 8px;
  background: var(--surface-badge);
  color: var(--ink-muted);
  font-size: 11px;
  line-height: 18px;
}

.item-actions {
  display: flex;
  gap: 6px;
  margin-top: 6px;
}

.action {
  padding: 3px 10px;
  border: 1px solid var(--line-control);
  border-radius: 5px;
  background: var(--surface);
  font-size: 12px;
}

.action:hover {
  background: var(--surface-pressed);
}

.action:active {
  border-color: var(--line-card-hover);
}

.action:focus-visible {
  outline: 2px solid var(--focus);
  outline-offset: 1px;
}

.action.danger {
  color: var(--danger);
}

/* 비활성은 흐림, 바탕, 커서 세 가지로 보인다. */
.action:disabled {
  opacity: 0.5;
  background: var(--surface-pressed);
  cursor: not-allowed;
}

.empty {
  flex: 1;
  margin: 0;
  padding: 40px 10px;
  text-align: center;
  color: var(--ink-subtle);
}

.footer {
  flex: none;
  padding: 8px 10px;
  border-top: 1px solid var(--line);
  color: var(--ink-subtle);
  font-size: 12px;
  text-align: center;
}
</style>
