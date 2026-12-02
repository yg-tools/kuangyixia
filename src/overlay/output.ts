/** Shared across editor mounts: one output at a time, no late UI completion. */
export class OutputGate {
  private token = 0;
  busy = false;
  release(): void {
    this.token++;
    this.busy = false;
  }
  async run(work: () => Promise<unknown>, current: () => boolean, done: () => void): Promise<boolean> {
    if (this.busy || !current()) return false;
    const myToken = ++this.token;
    this.busy = true;
    try {
      await work();
      if (this.token === myToken && current()) done();
      return true;
    } finally {
      if (this.token === myToken) this.busy = false;
    }
  }
}
export const outputGate = new OutputGate();
