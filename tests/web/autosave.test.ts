// 자동 저장 테스트. `npm run test:web`으로 돌린다. 시계는 가짜로 돌린다.
import { beforeEach, afterEach, mock, test } from "node:test";
import assert from "node:assert/strict";
import { AutoSaver } from "../../src/autosave.ts";

beforeEach(() => mock.timers.enable({ apis: ["setTimeout"] }));
afterEach(() => mock.timers.reset());

/** 기다리던 Promise들이 끝나게 한다. setImmediate는 가짜 시계가 아니다. */
const settle = () => new Promise((resolve) => setImmediate(resolve));

/** 저장을 기록하고, 원하면 끝내지 않고 붙잡아 둔다. */
function recorder() {
  const saves: string[] = [];
  const failing: boolean[] = [];
  let hold: { resolve: () => void; reject: (e: Error) => void } | null = null;
  let holdNext = false;
  let failNext = 0;
  const save = (content: string) => {
    saves.push(content);
    if (failNext > 0) {
      failNext -= 1;
      return Promise.reject(new Error("디스크 오류"));
    }
    if (holdNext) {
      holdNext = false;
      return new Promise<void>((resolve, reject) => (hold = { resolve, reject }));
    }
    return Promise.resolve();
  };
  return {
    saves,
    failing,
    save,
    onFailing: (f: boolean) => failing.push(f),
    holdNextSave: () => (holdNext = true),
    failNextSaves: (n: number) => (failNext = n),
    release: () => hold?.resolve(),
  };
}

test("입력이 멈추고 0.5초 뒤에 저장하고, 계속 입력해도 3초마다 저장한다", async () => {
  const r = recorder();
  const saver = new AutoSaver("", r.save, r.onFailing);
  saver.update("가");
  mock.timers.tick(499);
  await settle();
  assert.deepEqual(r.saves, []);
  mock.timers.tick(1);
  await settle();
  assert.deepEqual(r.saves, ["가"]);

  // 0.4초마다 한 글자씩 3.2초 동안 친다. 쉬는 틈이 없어도 3초가 되면 저장한다.
  for (let i = 1; i <= 8; i++) {
    saver.update("가".repeat(i + 1));
    mock.timers.tick(400);
    await settle();
  }
  assert.deepEqual(r.saves, ["가", "가".repeat(9)]);
});

test("원래 내용으로 되돌리면 저장하지 않는다", async () => {
  const r = recorder();
  const saver = new AutoSaver("처음", r.save, r.onFailing);
  saver.update("처음 고침");
  saver.update("처음");
  mock.timers.tick(5000);
  await settle();
  assert.deepEqual(r.saves, []);
  assert.equal(saver.isDirty, false);
});

test("저장하는 동안 고친 내용도 이어서 저장한다", async () => {
  const r = recorder();
  const saver = new AutoSaver("", r.save, r.onFailing);
  r.holdNextSave();
  saver.update("가");
  const first = saver.flush();
  saver.update("가나");
  r.release();
  await first;
  assert.deepEqual(r.saves, ["가", "가나"]);
  assert.equal(saver.isDirty, false);
});

test("저장하는 동안 처음 내용으로 되돌려도 그 내용을 저장한다", async () => {
  const r = recorder();
  const saver = new AutoSaver("처음", r.save, r.onFailing);
  r.holdNextSave();
  saver.update("고침");
  const flushing = saver.flush();
  saver.update("처음");
  r.release();
  await flushing;
  assert.deepEqual(r.saves, ["고침", "처음"], "DB에는 '고침'이 들어갔으므로 '처음'을 다시 저장해야 한다");
});

test("flush는 하던 저장이 끝날 때 같이 끝난다", async () => {
  const r = recorder();
  const saver = new AutoSaver("", r.save, r.onFailing);
  r.holdNextSave();
  saver.update("가");
  const a = saver.flush();
  const b = saver.flush();
  assert.equal(a, b);
  r.release();
  await b;
  assert.deepEqual(r.saves, ["가"]);
});

test("실패하면 알리고, 1초 뒤부터 간격을 늘려 가며 다시 시도한다", async () => {
  const r = recorder();
  const saver = new AutoSaver("", r.save, r.onFailing);
  r.failNextSaves(2);
  saver.update("가");
  await assert.rejects(saver.flush());
  assert.deepEqual(r.failing, [true]);

  mock.timers.tick(1000);
  await settle();
  assert.equal(r.saves.length, 2, "1초 뒤 다시 시도한다");
  mock.timers.tick(1999);
  await settle();
  assert.equal(r.saves.length, 2, "두 번째는 2초 뒤다");
  mock.timers.tick(1);
  await settle();
  assert.deepEqual(r.saves, ["가", "가", "가"]);
  assert.deepEqual(r.failing, [true, true, false]);
  assert.equal(saver.isDirty, false);
});

test("dispose한 뒤에는 다시 시도하지 않고 상태도 알리지 않는다", async () => {
  const r = recorder();
  const saver = new AutoSaver("", r.save, r.onFailing);
  r.holdNextSave();
  saver.update("가");
  const flushing = saver.flush();
  saver.dispose();
  r.release();
  await flushing;
  assert.deepEqual(r.saves, ["가"], "이미 하던 저장은 끝낸다");
  assert.deepEqual(r.failing, [], "다른 메모로 바뀐 뒤라 상태를 알리지 않는다");

  r.failNextSaves(1);
  saver.update("가나");
  await assert.rejects(saver.flush());
  mock.timers.tick(60_000);
  await settle();
  assert.equal(r.saves.length, 2, "다시 시도하지 않는다");
  assert.deepEqual(r.failing, []);
});
