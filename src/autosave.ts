// 자동 저장. 입력이 멈추고 0.5초 뒤 저장하고, 계속 입력해도 최대 3초마다 저장한다.
// 저장 결과로 편집기 내용을 바꾸지 않는다. 한글 조합이 깨지기 때문이다.
// 브라우저 전용 API를 쓰지 않는다. tests/web에서 node로 시험한다.

const RETRY_MIN_MS = 1000;
const RETRY_MAX_MS = 10000;

export class AutoSaver {
  private saved: string;
  private latest: string;
  private idleTimer: ReturnType<typeof setTimeout> | undefined;
  private maxTimer: ReturnType<typeof setTimeout> | undefined;
  private retryTimer: ReturnType<typeof setTimeout> | undefined;
  private retryDelay = RETRY_MIN_MS;
  private running: Promise<void> | null = null;
  private disposed = false;
  private readonly save: (content: string) => Promise<unknown>;
  /** 저장 실패 상태가 바뀔 때 부른다. */
  private readonly onFailingChange: (failing: boolean) => void;
  private readonly idleMs: number;
  private readonly maxMs: number;

  // 생성자 매개변수로 필드를 만드는 TypeScript 문법은 쓰지 않는다. node가 타입만 지우고 돌릴 수 있게 한다.
  constructor(
    initial: string,
    save: (content: string) => Promise<unknown>,
    onFailingChange: (failing: boolean) => void,
    idleMs = 500,
    maxMs = 3000,
  ) {
    this.saved = initial;
    this.latest = initial;
    this.save = save;
    this.onFailingChange = onFailingChange;
    this.idleMs = idleMs;
    this.maxMs = maxMs;
  }

  get isDirty(): boolean {
    return this.latest !== this.saved;
  }

  update(content: string): void {
    this.latest = content;
    clearTimeout(this.idleTimer);
    if (!this.isDirty) {
      clearTimeout(this.maxTimer);
      this.maxTimer = undefined;
      return;
    }
    this.idleTimer = setTimeout(() => this.flushQuietly(), this.idleMs);
    if (this.maxTimer === undefined) {
      this.maxTimer = setTimeout(() => this.flushQuietly(), this.maxMs);
    }
  }

  /** 지금까지 입력한 내용을 모두 저장한다. 저장에 실패하면 거부되고, 뒤에서 다시 시도한다. */
  flush(): Promise<void> {
    this.clearTimers();
    if (!this.running) {
      this.running = this.run().finally(() => {
        this.running = null;
      });
    }
    return this.running;
  }

  dispose(): void {
    this.disposed = true;
    this.clearTimers();
  }

  private async run(): Promise<void> {
    while (this.latest !== this.saved) {
      const content = this.latest;
      try {
        await this.save(content);
      } catch (e) {
        // 다른 메모로 바꾼 뒤에 끝난 저장이 새 메모의 상태를 바꾸지 않게 한다.
        if (!this.disposed) this.onFailingChange(true);
        this.scheduleRetry();
        throw e;
      }
      this.saved = content;
      this.retryDelay = RETRY_MIN_MS;
      if (!this.disposed) this.onFailingChange(false);
    }
  }

  private flushQuietly(): void {
    this.flush().catch(() => {});
  }

  private scheduleRetry(): void {
    if (this.disposed) return;
    clearTimeout(this.retryTimer);
    this.retryTimer = setTimeout(() => this.flushQuietly(), this.retryDelay);
    this.retryDelay = Math.min(this.retryDelay * 2, RETRY_MAX_MS);
  }

  private clearTimers(): void {
    clearTimeout(this.idleTimer);
    clearTimeout(this.maxTimer);
    clearTimeout(this.retryTimer);
    this.idleTimer = undefined;
    this.maxTimer = undefined;
    this.retryTimer = undefined;
  }
}
