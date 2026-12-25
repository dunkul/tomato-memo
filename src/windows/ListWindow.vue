<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref, shallowRef } from "vue";
import { api, type NoteSummary, type UnlistenFn } from "../api";
import SettingsPage from "../components/SettingsPage.vue";

// 목록에서는 메모를 편집하지 않는다. 편집은 메모 창 한 곳에서만 한다.

type Tab = "notes" | "trash" | "settings";
const TABS: readonly string[] = ["notes", "trash", "settings"];

function asTab(value: string): Tab {
  return TABS.includes(value) ? (value as Tab) : "notes";
}

const tab = ref<Tab>(asTab(api.initialListTab()));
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
const unlisteners: UnlistenFn[] = [];

async function load() {
  // 설정 탭에는 메모 목록이 없다. 다른 탭으로 돌아오면 그때 읽는다.
  if (tab.value === "settings") return;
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
    unlisteners.push(await api.onNotesChanged(() => scheduleReload(150)));
    unlisteners.push(await api.onListTab((next) => switchTab(asTab(next))));
  } catch (e) {
    message.value = `메모가 바뀌어도 목록에 반영되지 않습니다. ${e}`;
  }
  await api.windowReady().catch(() => {});
  await nextTick();
  if (tab.value !== "settings") search.value?.focus();
});

onBeforeUnmount(() => {
  unlisteners.forEach((off) => off());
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
    <!-- 메모는 글자 탭으로 왼쪽에, 휴지통과 설정은 아이콘 탭으로 오른쪽 끝에 둔다. -->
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
      <span class="tabs-gap" />
      <button
        role="tab"
        class="tab icon-tab"
        :class="{ active: tab === 'trash' }"
        :aria-selected="tab === 'trash'"
        title="휴지통"
        aria-label="휴지통"
        @click="switchTab('trash')"
      >
        <svg viewBox="0 0 16 16" aria-hidden="true">
          <path d="M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.6 8.5h5.8l.6-8.5M7 7v4M9 7v4" />
        </svg>
      </button>
      <button
        role="tab"
        class="tab icon-tab"
        :class="{ active: tab === 'settings' }"
        :aria-selected="tab === 'settings'"
        title="설정"
        aria-label="설정"
        @click="switchTab('settings')"
      >
        <svg viewBox="0 0 16 16" aria-hidden="true">
          <path
            d="M12.77 6.51 L14.50 6.84 L14.50 9.16 L12.77 9.49 L12.43 10.33 L13.41 11.78 L11.78 13.41 L10.33 12.43 L9.49 12.77 L9.16 14.50 L6.84 14.50 L6.51 12.77 L5.67 12.43 L4.22 13.41 L2.59 11.78 L3.57 10.33 L3.23 9.49 L1.50 9.16 L1.50 6.84 L3.23 6.51 L3.57 5.67 L2.59 4.22 L4.22 2.59 L5.67 3.57 L6.51 3.23 L6.84 1.50 L9.16 1.50 L9.49 3.23 L10.33 3.57 L11.78 2.59 L13.41 4.22 L12.43 5.67 Z"
          />
          <circle cx="8" cy="8" r="2.1" />
        </svg>
      </button>
    </nav>

    <SettingsPage v-if="tab === 'settings'" />
    <!-- 설정 탭에 있는 동안에도 검색어가 남도록 숨기기만 한다. -->
    <div v-show="tab !== 'settings'" class="pane">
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

.tabs-gap {
  flex: 1;
}

.icon-tab {
  display: grid;
  place-items: center;
  width: 36px;
  padding: 6px 0;
}

.icon-tab svg {
  width: 18px;
  height: 18px;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.4;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.tab:hover {
  color: var(--ink);
}

.pane {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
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
