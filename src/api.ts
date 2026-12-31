/** Client for Everdo's documented HTTP API: https://everdo.net/docs/advanced/api/ */

import { EverdoError } from './errors.ts';

const TIMEOUT_MS = 10_000;

export class EverdoApi {
  readonly #baseUrl: string;

  readonly #key: string;

  constructor(baseUrl: string, key: string) {
    this.#baseUrl = baseUrl;
    this.#key = key;
  }

  async add(title: string, note: string | null, focused: boolean): Promise<string> {
    const response = await this.#fetch('/api/items', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ title, note, isFocused: focused }),
    });
    const { id } = (await response.json()) as { id?: string };
    if (!id) throw new EverdoError("Everdo's API did not return the new item's id");
    return id.toUpperCase();
  }

  /** Resolves when the API answers with the configured key. */
  async check(): Promise<void> {
    await this.#fetch('/time');
  }

  async #fetch(path: string, init: BunFetchRequestInit = {}): Promise<Response> {
    let response: Response;
    try {
      response = await fetch(`${this.#baseUrl}${path}?${new URLSearchParams({ key: this.#key })}`, {
        ...init,
        signal: AbortSignal.timeout(TIMEOUT_MS),
        // Everdo generates a self-signed certificate; its own docs use `curl -k`. This is only
        // acceptable because we talk to Everdo over loopback.
        tls: { rejectUnauthorized: false },
      });
    } catch (error) {
      throw new EverdoError(`Everdo's API at ${this.#baseUrl} did not answer: ${error}`, {
        cause: error,
      });
    }
    if (!response.ok) {
      throw new EverdoError(`Everdo's API refused the request: HTTP ${response.status}`);
    }
    return response;
  }
}
