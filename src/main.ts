import { createApp } from "vue";
import "./styles.css";
import { api } from "./api";

// 새로고침과 인쇄는 쓸 일이 없고, 새로고침은 입력 중인 내용을 날릴 수 있다.
window.addEventListener(
  "keydown",
  (e) => {
    const ctrl = e.ctrlKey || e.metaKey;
    const key = e.key.toLowerCase();
    if (e.key === "F5" || (ctrl && (key === "r" || key === "p"))) e.preventDefault();
  },
  true,
);

// 입력란과 편집기에서는 잘라내기·복사·붙여넣기 메뉴를 쓴다. 다른 곳의 웹 메뉴는 막는다.
window.addEventListener("contextmenu", (e) => {
  const target = e.target as HTMLElement | null;
  if (!target?.closest("textarea, input, [contenteditable='true']")) e.preventDefault();
});

// 창 라벨로 어떤 화면을 띄울지 정한다. 편집기가 큰 편이라 그 창의 화면만 불러온다.
const label = api.currentLabel();
const screen =
  label === "list"
    ? import("./windows/ListWindow.vue")
    : label === "tabs"
      ? import("./windows/TabsWindow.vue")
      : label.startsWith("note-")
        ? import("./windows/NoteWindow.vue")
        : null;
screen?.then((module) => createApp(module.default).mount("#app"));
