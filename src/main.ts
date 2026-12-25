import { createApp } from "vue";
import "./styles.css";
import { api } from "./api";
import NoteWindow from "./windows/NoteWindow.vue";

// 창 라벨로 어떤 화면을 띄울지 정한다. 목록 창(`list`)은 3단계에서 더한다.
const label = api.currentLabel();
if (label.startsWith("note-")) {
  createApp(NoteWindow).mount("#app");
}
