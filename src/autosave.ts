// 자동 저장. 입력이 멈추고 0.5초 뒤 저장하고, 계속 입력해도 최대 3초마다 저장한다.
// 저장 결과로 textarea 값을 바꾸지 않는다. 한글 조합이 깨지기 때문이다.

const RETRY_MIN_MS = 1000;
const RETRY_MAX_MS = 10000;

export class AutoSaver {
  private saved: string;
  private latest: string;
  private idleTimer: number | undefined;
  private maxTimer: number | undefined;
  private retryTimer: number | undefined;
  private retryDelay = RETRY_MIN_MS;
  private running: Promise<void> | null = null;
  private disposed = false;

  constructor(
    initial: string,
    private readonly save: (content: string) => Promise<unknown>,
    /** 저장 실패 상태가 바뀔 때 부른다. */
    private readonly onFailingChange: (failing: boolean) => void,
    private readonly idleMs = 500,
    private readonly maxMs = 3000,
  ) {
    this.saved = initial;
    this.latest = initial;
  }

  get isDirty(): boolean {
    return this.latest !== this.saved;
  }

  update(content: string): void {
    this.latest = content;
    window.clearTimeout(this.idleTimer);
    if (!this.isDirty) {
      window.clearTimeout(this.maxTimer);
      this.maxTimer = undefined;
      return;
    }
    this.idleTimer = window.setTimeout(() => this.flushQuietly(), this.idleMs);
    if (this.maxTimer === undefined) {
      this.maxTimer = window.setTimeout(() => this.flushQuietly(), this.maxMs);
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
        this.onFailingChange(true);
        this.scheduleRetry();
        throw e;
      }
      this.saved = content;
      this.retryDelay = RETRY_MIN_MS;
      this.onFailingChange(false);
    }
  }

  private flushQuietly(): void {
    this.flush().catch(() => {});
  }

  private scheduleRetry(): void {
    if (this.disposed) return;
    window.clearTimeout(this.retryTimer);
    this.retryTimer = window.setTimeout(() => this.flushQuietly(), this.retryDelay);
    this.retryDelay = Math.min(this.retryDelay * 2, RETRY_MAX_MS);
  }

  private clearTimers(): void {
    window.clearTimeout(this.idleTimer);
    window.clearTimeout(this.maxTimer);
    window.clearTimeout(this.retryTimer);
    this.idleTimer = undefined;
    this.maxTimer = undefined;
    this.retryTimer = undefined;
  }
}

/** 비어 있지 않은 첫 줄이 제목이다. 없으면 "새 메모". */
export function titleOf(content: string): string {
  for (const line of content.split("\n")) {
    const trimmed = line.trim();
    if (trimmed) return trimmed;
  }
  return "새 메모";
}
