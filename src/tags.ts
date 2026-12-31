import { type Fields, importTag, newId } from './changes.ts';
import type { Tag } from './database.ts';
import { EverdoError } from './errors.ts';

/** Maps tag titles to ids, collecting the ones that must be created with the import. */
export class TagResolver {
  readonly #tags: Tag[];

  readonly #createMissing: boolean;

  readonly #new: Tag[] = [];

  constructor(tags: Tag[], createMissing: boolean) {
    this.#tags = tags;
    this.#createMissing = createMissing;
  }

  resolve(title: string, kind: 'contact' | 'label'): string {
    const known = [...this.#tags, ...this.#new].find(
      (tag) =>
        (tag.type === 'contact') === (kind === 'contact') &&
        tag.title.toLowerCase() === title.toLowerCase(),
    );
    if (known) return known.id;
    if (!this.#createMissing) {
      throw new EverdoError(
        `No ${kind} titled '${title}'. Check list_tags, or pass create_missing_tags=true`,
      );
    }
    const tag = { id: newId(), title, type: kind };
    this.#new.push(tag);
    return tag.id;
  }

  newTagDocuments(now: number): Fields[] {
    return this.#new.map(({ id, title, type }) =>
      importTag(id, title, type === 'contact' ? 'c' : 'l', now),
    );
  }
}
