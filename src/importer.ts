/**
 * Runs Everdo's own "Import Data as JSON" menu command in a headless instance.
 *
 * Import is the only documented way to edit existing items. It has no command-line or HTTP
 * equivalent, so the menu is clicked through Chromium's DevTools port and the native GTK file
 * dialog is answered with xdotool. Each step waits for its visible effect instead of sleeping,
 * and callers confirm the outcome in the database.
 */

import { rmSync, writeFileSync } from 'node:fs';

import type { ImportDocument } from './changes.ts';
import { DevToolsPage, FIND_SELECTOR, FIND_TEXT } from './devtools.ts';
import { EverdoError } from './errors.ts';
import { log } from './log.ts';

const DIALOG_TITLE = 'Import Everdo Json';
const MENU_BUTTON = '#settings';
const MENU_ENTRY = 'Import Data as JSON';
const SKIP_SYNC_OFFER = 'Continue without sync';
const ATTEMPTS = 3;
// Generous, because it only delays failures and slow computers need it.
const TIMEOUT_MS = 15_000;
const POLL_MS = 50;
const GTK_SETTLE_MS = 300;

export class HeadlessImporter {
  readonly #devtoolsUrl: string;

  readonly #documentPath: string;

  constructor(devtoolsUrl: string, documentPath: string) {
    this.#devtoolsUrl = devtoolsUrl;
    this.#documentPath = documentPath;
  }

  async run(build: () => ImportDocument, confirm: () => Promise<void>): Promise<void> {
    try {
      await this.#import(build);
      // Everdo may read the file after its dialog closes, so keep it until then.
      await confirm();
    } finally {
      rmSync(this.#documentPath, { force: true });
    }
  }

  async #import(build: () => ImportDocument, attempt = 1): Promise<void> {
    try {
      await this.#attempt(build);
    } catch (error) {
      // Retrying is safe: imports are upserts keyed by id.
      log(`Import attempt ${attempt}/${ATTEMPTS} failed`, error);
      if (attempt === ATTEMPTS) throw error;
      await this.#import(build, attempt + 1);
    }
  }

  async #attempt(build: () => ImportDocument): Promise<void> {
    await closeLeftoverDialog();
    {
      using page = await DevToolsPage.open(this.#devtoolsUrl);
      await reachMainWindow(page);
      await page.click(FIND_SELECTOR, MENU_BUTTON);
      await waitUntil(() => page.find(FIND_TEXT, MENU_ENTRY), 'the main menu to open');
      await page.click(FIND_TEXT, MENU_ENTRY);
    }
    await waitUntil(dialogIsOpen, 'the import dialog to open');
    await Bun.sleep(GTK_SETTLE_MS);
    // "/" makes GTK swap in its path field and drops keys typed meanwhile, so the path is
    // only typed once that field has had time to appear.
    await xdotool('key', 'slash');
    await Bun.sleep(GTK_SETTLE_MS);
    await xdotool('key', 'ctrl+a');
    await xdotool('type', '--delay', '12', this.#documentPath);
    await Bun.sleep(GTK_SETTLE_MS);
    writeFileSync(this.#documentPath, JSON.stringify(build()), { mode: 0o600 });
    await xdotool('key', 'Return');
    await waitUntil(async () => !(await dialogIsOpen()), 'Everdo to accept the file');
  }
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

async function closeLeftoverDialog(): Promise<void> {
  await waitUntil(async () => {
    if (!(await dialogIsOpen())) return true;
    await xdotool('key', 'Escape');
    await Bun.sleep(GTK_SETTLE_MS);
    return false;
  }, 'a leftover import dialog to close');
}

async function dialogIsOpen(): Promise<boolean> {
  // xdotool exits with 1 when nothing matches, so the exit code is not checked.
  const { stdout } = await runXdotool('search', '--onlyvisible', '--name', DIALOG_TITLE);
  return stdout.trim() !== '';
}

async function xdotool(...args: string[]): Promise<void> {
  const { exitCode, stderr } = await runXdotool(...args);
  if (exitCode !== 0) throw new EverdoError(`xdotool ${args[0]} failed: ${stderr.trim()}`);
}

async function runXdotool(...args: string[]) {
  const { env } = process;
  const run = Bun.spawn(['xdotool', ...args], { env, stderr: 'pipe', timeout: TIMEOUT_MS });
  const [stdout, stderr, exitCode] = await Promise.all([
    run.stdout.text(),
    run.stderr.text(),
    run.exited,
  ]);
  return { stdout, stderr, exitCode };
}

async function waitUntil(condition: () => Promise<unknown>, description: string): Promise<void> {
  const deadline = performance.now() + TIMEOUT_MS;
  while (!(await condition())) {
    if (performance.now() >= deadline) {
      throw new EverdoError(`Timed out waiting for ${description}`);
    }
    await Bun.sleep(POLL_MS);
  }
}
