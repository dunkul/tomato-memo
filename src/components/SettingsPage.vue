<script setup lang="ts">
import { onMounted, ref } from "vue";
import { api, type BackupFile } from "../api";

// 목록 창의 설정 탭. 자동 실행, 내보내기, 백업과 복원.

const autostart = ref<boolean | null>(null);
const backups = ref<BackupFile[]>([]);
const version = ref("");
/** 지금 하고 있는 일. 그동안 다른 단추를 막는다. */
const busy = ref(false);
const notice = ref<{ text: string; error: boolean } | null>(null);

function tell(text: string, error = false) {
  notice.value = { text, error };
}

async function loadBackups() {
  try {
    backups.value = await api.listBackups();
  } catch (e) {
    tell(`백업 목록을 읽지 못했습니다. ${e}`, true);
  }
}

onMounted(async () => {
  void loadBackups();
  api.getAutostart().then(
    (on) => (autostart.value = on),
    (e) => tell(`자동 실행 설정을 읽지 못했습니다. ${e}`, true),
  );
  api.appVersion().then((v) => (version.value = v), () => {});
});

/** 하나씩만 한다. 끝나면 백업 목록을 다시 읽는다. */
async function run(task: () => Promise<void>) {
  if (busy.value) return;
  busy.value = true;
  notice.value = null;
  try {
    await task();
  } catch (e) {
    tell(`${e}`, true);
  } finally {
    busy.value = false;
    void loadBackups();
  }
}

function toggleAutostart() {
  if (autostart.value === null) return;
  const next = !autostart.value;
  void run(async () => {
    await api.setAutostart(next);
    autostart.value = next;
  });
}

function exportNotes() {
  void run(async () => {
    const result = await api.exportNotes();
    if (!result) return;
    tell(
      result.failed > 0
        ? `메모 ${result.written}개를 내보냈습니다. ${result.failed}개는 내보내지 못했습니다.`
        : `메모 ${result.written}개를 내보냈습니다.`,
      result.failed > 0,
    );
  });
}

function backupNow() {
  void run(async () => {
    await api.backupNow();
    tell("백업했습니다.");
  });
}

function restore(name: string) {
  void run(async () => {
    if (await api.restoreBackup(name)) tell("백업한 때로 되돌렸습니다.");
  });
}

function openFolder() {
  void run(() => api.openBackupFolder());
}

const timeFormat = new Intl.DateTimeFormat("ko-KR", { hour: "numeric", minute: "2-digit" });
const dateFormat = new Intl.DateTimeFormat("ko-KR", {
  month: "long",
  day: "numeric",
  hour: "numeric",
  minute: "2-digit",
});
const yearFormat = new Intl.DateTimeFormat("ko-KR", {
  year: "numeric",
  month: "long",
  day: "numeric",
  hour: "numeric",
  minute: "2-digit",
});

function formatDate(ms: number): string {
  const date = new Date(ms);
  return date.getFullYear() === new Date().getFullYear() ? dateFormat.format(date) : yearFormat.format(date);
}

function lastBackupText(): string {
  const last = backups.value[0];
  if (!last) return "아직 백업이 없습니다";
  const date = new Date(last.createdAt);
  const when = date.toDateString() === new Date().toDateString() ? `오늘 ${timeFormat.format(date)}` : formatDate(last.createdAt);
  return `마지막 백업 ${when}`;
}

const KIND_NAMES: Record<BackupFile["kind"], string | null> = {
  daily: null,
  beforeRestore: "복원 직전",
  beforeMigration: "업데이트 직전",
};
</script>

<template>
  <div class="settings">
    <div class="page">
      <div v-if="notice" class="notice" :class="{ error: notice.error }" :role="notice.error ? 'alert' : 'status'">
        <span>{{ notice.text }}</span>
        <button class="notice-close" @click="notice = null">닫기</button>
      </div>

      <section class="section">
        <div class="card">
          <div class="row">
            <span class="row-text" id="autostart-label">Windows를 켤 때 시작</span>
            <button
              class="switch"
              role="switch"
              :aria-checked="autostart === true"
              aria-labelledby="autostart-label"
              :disabled="autostart === null || busy"
              @click="toggleAutostart"
            />
          </div>
        </div>
      </section>

      <section class="section">
        <h2 class="section-title">내보내기</h2>
        <div class="card">
          <div class="row">
            <span class="row-text">모든 메모를 txt로 저장</span>
            <button class="action" :disabled="busy" @click="exportNotes">내보내기</button>
          </div>
        </div>
      </section>

      <section class="section">
        <h2 class="section-title">백업</h2>
        <div class="card">
          <div class="row">
            <span class="row-text">{{ lastBackupText() }}</span>
            <button class="action" :disabled="busy" @click="backupNow">지금 백업</button>
          </div>
          <ul v-if="backups.length" class="backups">
            <li v-for="item in backups" :key="item.name" class="backup">
              <span class="backup-date">{{ formatDate(item.createdAt) }}</span>
              <span v-if="KIND_NAMES[item.kind]" class="badge">{{ KIND_NAMES[item.kind] }}</span>
              <button class="action" :disabled="busy" :title="item.name" @click="restore(item.name)">복원</button>
            </li>
          </ul>
          <div class="row">
            <button class="link" :disabled="busy" @click="openFolder">백업 폴더 열기</button>
          </div>
        </div>
      </section>
    </div>
    <footer class="footer">토마토메모 {{ version }}</footer>
  </div>
</template>

<style scoped>
.settings {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

.page {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: 4px 10px 10px;
}

.section {
  margin-top: 10px;
}

.section-title {
  margin: 0 2px 6px;
  color: var(--ink-muted);
  font-size: 12px;
  font-weight: 600;
}

.card {
  border: 1px solid var(--line-card);
  border-radius: 8px;
  background: var(--surface);
}

.row {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 10px 12px;
}

.row + .row,
.backups + .row {
  border-top: 1px solid var(--line);
}

.row-text {
  flex: 1;
  min-width: 0;
}

.action {
  flex: none;
  padding: 3px 10px;
  border: 1px solid var(--line-control);
  border-radius: 5px;
  background: var(--surface);
  color: var(--ink);
  font-size: 12px;
}

.action:hover:not(:disabled) {
  background: var(--surface-pressed);
}

.action:active:not(:disabled) {
  border-color: var(--line-card-hover);
}

.action:disabled,
.link:disabled,
.switch:disabled {
  opacity: 0.55;
}

.action:focus-visible,
.link:focus-visible,
.switch:focus-visible,
.notice-close:focus-visible {
  outline: 2px solid var(--focus);
  outline-offset: 1px;
}

/* 켜고 끄는 스위치. 켜면 손잡이가 오른쪽으로 간다. */
.switch {
  flex: none;
  position: relative;
  width: 34px;
  height: 20px;
  padding: 0;
  border: 0;
  border-radius: 10px;
  background: var(--field-edge);
}

.switch::after {
  content: "";
  position: absolute;
  top: 3px;
  left: 3px;
  width: 14px;
  height: 14px;
  border-radius: 50%;
  background: var(--surface);
  transition: transform 0.15s ease;
}

.switch[aria-checked="true"] {
  background: var(--focus);
}

.switch[aria-checked="true"]::after {
  transform: translateX(14px);
}

@media (prefers-reduced-motion: reduce) {
  .switch::after {
    transition: none;
  }
}

.backups {
  margin: 0;
  padding: 0;
  border-top: 1px solid var(--line);
  list-style: none;
}

.backup {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 7px 12px;
}

.backup + .backup {
  border-top: 1px solid var(--line);
}

.backup-date {
  flex: 1;
  font-size: 13px;
}

.badge {
  padding: 0 6px;
  border-radius: 8px;
  background: var(--surface-badge);
  color: var(--ink-muted);
  font-size: 11px;
  line-height: 18px;
}

.link {
  padding: 0;
  border: 0;
  background: transparent;
  color: var(--ink-muted);
  font-size: 12px;
  text-decoration: underline;
}

.link:hover:not(:disabled) {
  color: var(--ink);
}

.notice {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 6px;
  padding: 6px 10px;
  border-radius: 6px;
  background: var(--surface-badge);
  color: var(--ink);
  font-size: 12px;
}

.notice.error {
  background: var(--error-bg);
  color: var(--error-ink);
}

.notice span {
  flex: 1;
}

.notice-close {
  border: 0;
  background: transparent;
  color: inherit;
  font-size: 12px;
  text-decoration: underline;
}

.footer {
  flex: none;
  padding: 8px 12px;
  border-top: 1px solid var(--line);
  color: var(--ink-subtle);
  font-size: 12px;
}
</style>
