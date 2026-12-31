/** The few DevTools commands needed to click visible elements in Everdo's window. */

const TIMEOUT_MS = 15_000;
const MENU_BUTTON = '#settings';
const MENU_ENTRY = 'Import Data as JSON';
const SKIP_SYNC_OFFER = 'Continue without sync';
const POLL_MS = 50;
const GTK_SETTLE_MS = 300;

// Both return the element's centre, or null while it is hidden or covered by a dialog.
const CENTRE = `
  if (!e || !e.getClientRects().length) return null;
  const b = e.getBoundingClientRect(), x = b.x + b.width / 2, y = b.y + b.height / 2;
  const top = document.elementFromPoint(x, y);
  return top && (e.contains(top) || top.contains(e)) ? [x, y] : null;`;
export const FIND_SELECTOR = `(s => { const e = document.querySelector(s); ${CENTRE} })`;
export const FIND_TEXT = `(t => {
  const e = [...document.querySelectorAll('button, a, li, div, span')]
    .filter(e => e.textContent.trim() === t && e.getClientRects().length).pop();
  ${CENTRE} })`;

interface Reply {
  id?: number;
  error?: { message: string };
  result?: { result?: { value?: unknown } };
}

export class DevToolsPage {
  readonly #socket: WebSocket;

  #lastId = 0;

  private constructor(socket: WebSocket) {
    this.#socket = socket;
  }

  static async open(devtoolsUrl: string): Promise<DevToolsPage> {
    try {
      const signal = AbortSignal.timeout(TIMEOUT_MS);
      const response = await fetch(`${devtoolsUrl}/json/list`, { signal });
      const pages = (await response.json()) as { url: string; webSocketDebuggerUrl: string }[];
      const window = pages.find(({ url }) => url.endsWith('/index.html'));
      if (!window) throw new Error('its page is not loaded');
      const socket = new WebSocket(window.webSocketDebuggerUrl);
      await nextEvent(socket, 'open');
      return new DevToolsPage(socket);
    } catch (error) {
      throw new Error(`Cannot reach Everdo's window: ${error}`, { cause: error });
    }
  }

  [Symbol.dispose](): void {
    this.#socket.close();
  }

  /** Evaluates `finder(argument)` in the page. */
  async find(finder: string, argument: string): Promise<unknown> {
    const expression = `${finder}(${JSON.stringify(argument)})`;
    const reply = await this.#send('Runtime.evaluate', { expression, returnByValue: true });
    return reply?.result?.value;
  }

  async click(finder: string, argument: string): Promise<void> {
    const position = (await this.find(finder, argument)) as [number, number] | null | undefined;
    if (!position) throw new Error(`'${argument}' is not clickable`);
    const [x, y] = position;
    const button = { x, y, button: 'left', clickCount: 1 };
    await this.#send('Input.dispatchMouseEvent', { type: 'mousePressed', ...button });
    await this.#send('Input.dispatchMouseEvent', { type: 'mouseReleased', ...button });
  }

  async pressEscape(): Promise<void> {
    const key = { key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 };
    await this.#send('Input.dispatchKeyEvent', { type: 'keyDown', ...key });
    await this.#send('Input.dispatchKeyEvent', { type: 'keyUp', ...key });
  }

  /** Commands run one at a time, and no DevTools events are enabled: the next message replies. */
  async #send(method: string, params: object): Promise<Reply['result']> {
    this.#lastId += 1;
    const answered = nextEvent(this.#socket, 'message');
    this.#socket.send(JSON.stringify({ id: this.#lastId, method, params }));
    const { id, error, result } = JSON.parse(String((await answered).data)) as Reply;
    if (error || id !== this.#lastId) {
      throw new Error(`${method} failed: ${error?.message ?? 'unexpected reply'}`);
    }
    return result;
  }
}

function nextEvent(socket: WebSocket, type: 'open' | 'message') {
  const { promise, resolve, reject } = Promise.withResolvers<Event & { data?: unknown }>();
  const lost = () => reject(new Error("Lost contact with Everdo's window"));
  const listening = new AbortController();
  const timer = setTimeout(lost, TIMEOUT_MS);
  const { signal } = listening;
  socket.addEventListener(type, resolve, { signal });
  socket.addEventListener('close', lost, { signal });
  return promise.finally(() => {
    clearTimeout(timer);
    listening.abort();
  });
}

/** Dismisses first-run offers and stray dialogs until the menu button is clickable. */
export async function reachMainWindow(page: DevToolsPage): Promise<void> {
  await waitUntil(async () => {
    const menuIsOpen = await page.find(FIND_TEXT, MENU_ENTRY);
    if (!menuIsOpen && (await page.find(FIND_SELECTOR, MENU_BUTTON))) return true;
    if (await page.find(FIND_TEXT, SKIP_SYNC_OFFER)) await page.click(FIND_TEXT, SKIP_SYNC_OFFER);
    else await page.pressEscape();
    await Bun.sleep(GTK_SETTLE_MS);
    return false;
  }, "Everdo's main window");
}

async function waitUntil(condition: () => Promise<unknown>, description: string): Promise<void> {
  const deadline = performance.now() + TIMEOUT_MS;
  while (!(await condition())) {
    if (performance.now() >= deadline) {
      throw new Error(`Timed out waiting for ${description}`);
    }
    await Bun.sleep(POLL_MS);
  }
}
