<script setup lang="ts">
import { computed } from "vue";
import { parseLines } from "../markdown";

// 꾸민 모양(기획서 3.1.1). 내용은 읽기만 한다. 체크 상자와 쓰기 전환은 부모에게 알린다.

const props = defineProps<{ content: string; disabled?: boolean }>();
const emit = defineEmits<{
  /** 이 줄의 체크 상자를 바꿔 달라. raw는 그린 때의 줄 글자다. */
  toggle: [line: number, raw: string];
  /** 쓰기로 돌아간다. 줄이 null이면 내용 끝에 커서를 둔다. */
  edit: [line: number | null];
}>();

const lines = computed(() => parseLines(props.content));

function onCheckboxClick(e: MouseEvent, line: number, raw: string) {
  // 체크 표시는 내용이 바뀐 뒤 다시 그려서 바꾼다. 바꾸지 못하면 그대로 남는다.
  e.preventDefault();
  e.stopPropagation();
  if (!props.disabled) emit("toggle", line, raw);
}

function onClick(e: MouseEvent) {
  if (props.disabled) return;
  // 끌어서 글자를 고른 것이면 복사하려는 것이다. 쓰기로 돌아가지 않는다.
  const selection = window.getSelection();
  if (selection && !selection.isCollapsed) return;
  const row = (e.target as HTMLElement).closest<HTMLElement>("[data-line]");
  emit("edit", row ? Number(row.dataset.line) : null);
}

function onKeyDown(e: KeyboardEvent) {
  if (e.key !== "Enter" || e.target !== e.currentTarget || props.disabled) return;
  e.preventDefault();
  emit("edit", null);
}
</script>

<template>
  <div class="memo-view" tabindex="0" aria-label="메모 내용. Enter를 누르면 고칩니다" @click="onClick" @keydown="onKeyDown">
    <template v-for="l in lines" :key="l.line">
      <div
        v-if="l.kind === 'heading'"
        class="row heading"
        :class="`level-${l.level}`"
        role="heading"
        :aria-level="l.level"
        :data-line="l.line"
      >
        {{ l.text }}
      </div>
      <div
        v-else-if="l.kind === 'task'"
        class="row task"
        :class="{ checked: l.checked }"
        :style="{ '--indent': l.indent }"
        :data-line="l.line"
      >
        <input
          type="checkbox"
          class="box"
          :checked="l.checked"
          :disabled="disabled"
          :aria-label="l.text || '할 일'"
          @click="onCheckboxClick($event, l.line, l.raw)"
        />
        <span class="text">{{ l.text }}</span>
      </div>
      <div v-else-if="l.kind === 'bullet'" class="row bullet" :style="{ '--indent': l.indent }" :data-line="l.line">
        <span class="text">{{ l.text }}</span>
      </div>
      <div v-else class="row plain" :data-line="l.line">{{ l.text }}</div>
    </template>
  </div>
</template>

<style scoped>
.memo-view {
  overflow-y: auto;
  cursor: text;
  overflow-wrap: break-word;
  user-select: text;
}

.memo-view:focus-visible {
  outline: 2px solid var(--focus);
  outline-offset: -2px;
}

.row {
  min-height: 1lh;
  white-space: pre-wrap;
}

.heading {
  font-weight: 700;
}

.heading.level-1 {
  font-size: 1.2em;
}

.heading.level-2 {
  font-size: 1.1em;
}

.task,
.bullet {
  display: flex;
  align-items: flex-start;
  gap: 0.4em;
  padding-left: calc(var(--indent, 0) * 1.25em);
}

.bullet::before {
  content: "•";
  flex: none;
  width: 1em;
  text-align: center;
  color: var(--ink-muted);
}

.text {
  flex: 1;
  min-width: 0;
}

/* 상자를 글자 첫 줄 가운데에 맞춘다. */
.box {
  flex: none;
  width: 1em;
  height: 1em;
  margin: calc((1lh - 1em) / 2) 0 0;
  accent-color: var(--ink-muted);
  cursor: pointer;
}

.box:disabled {
  cursor: default;
}

.box:focus-visible {
  outline: 2px solid var(--focus);
  outline-offset: 1px;
}

.task.checked .text {
  color: var(--ink-subtle);
  text-decoration: line-through;
}
</style>
