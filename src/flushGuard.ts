// 종료나 보기 방식을 바꾸기 전의 저장 확인. 메모 창과 탭 창이 같이 쓴다.
//
// Rust는 모든 편집 창에 저장을 요청하고, 모두 저장했다고 답하면 창을 닫거나 앱을 끝낸다.
// 답한 뒤에 친 글자는 저장되지 않은 채 사라지므로, 저장하기 전에 입력을 잠그고 답한 뒤에도 잠가 둔다.
// Rust가 창을 닫지 않기로 하면 풀라는 알림을 보낸다. 알림이 오지 않아도 잠시 뒤 스스로 푼다.

import { api, type UnlistenFn } from "./api";

/** Rust는 답을 5초까지 기다리고, 그 뒤에는 바로 창을 닫거나 잠금을 풀라고 알린다. */
const RELEASE_FALLBACK_MS = 10_000;

export interface FlushGuardOptions {
  /** 조합 중인 한글을 확정한다. 잠근 뒤에 확정되면 그 글자가 버려진다. */
  endComposition: () => Promise<void>;
  /** 입력 중인 내용을 저장한다. 실패하면 false. */
  flush: () => Promise<boolean>;
  lock: () => void;
  unlock: () => void;
}

/** 저장 확인 요청에 답하기 시작한다. 돌려준 함수를 부르면 그만 듣고 잠금도 푼다. */
export async function answerFlushRequests(options: FlushGuardOptions): Promise<UnlistenFn> {
  /** 잠근 채 기다리는 요청 번호. */
  let held: number | null = null;
  let fallbackTimer: ReturnType<typeof setTimeout> | undefined;

  function release(requestId: number) {
    if (held !== requestId) return;
    held = null;
    clearTimeout(fallbackTimer);
    options.unlock();
  }

  const offRelease = await api.onFlushRelease(release);
  let offRequest: UnlistenFn;
  try {
    offRequest = await api.onFlushRequest(async (requestId) => {
      if (held !== null) release(held);
      await options.endComposition();
      options.lock();
      held = requestId;
      fallbackTimer = setTimeout(() => release(requestId), RELEASE_FALLBACK_MS);
      const ok = await options.flush();
      // 저장하지 못했으면 Rust는 창을 닫지 않는다. 바로 풀어서 계속 쓸 수 있게 한다.
      if (!ok) release(requestId);
      await api.flushDone(requestId, ok).catch(() => {});
    });
  } catch (e) {
    offRelease();
    throw e;
  }
  return () => {
    offRequest();
    offRelease();
    if (held !== null) release(held);
  };
}
