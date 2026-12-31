/** MCP tools. Thin wrappers: behaviour lives in `service`. */

import { McpServer, type ToolAnnotations } from '@modelcontextprotocol/server';
import { z } from 'zod';

import packageJson from '../package.json' with { type: 'json' };
import { log } from './log.ts';
import { itemUpdate, listQuery, newItem } from './model.ts';
import type { EverdoService } from './service.ts';

const INSTRUCTIONS = `Manages the user's Everdo GTD lists. Changes sync to their other computers
within seconds, and edits made there show up here. Use \`capture\` for quick inbox items. Other
writes take about 3 seconds per call however many items they carry, so batch them.`;

const READ = { readOnlyHint: true, openWorldHint: false };
const ADD = { readOnlyHint: false, destructiveHint: false, openWorldHint: false };
const EDIT = {
  readOnlyHint: false,
  destructiveHint: true,
  idempotentHint: true,
  openWorldHint: false,
};

const ids = z.array(z.string()).min(1).describe('Item ids or unambiguous prefixes');
const createMissingTags = z
  .boolean()
  .default(false)
  .describe('Create unknown tags and contacts instead of failing');

export function createServer(service: EverdoService, syncMode: string): McpServer {
  const server = new McpServer(
    { name: 'everdo', version: packageJson.version },
    { instructions: INSTRUCTIONS },
  );

  function tool<Input>(
    name: string,
    annotations: ToolAnnotations,
    description: string,
    inputSchema: z.ZodType<Input>,
    run: (input: Input) => object | Promise<object>,
  ) {
    server.registerTool(name, { description, annotations, inputSchema }, async (input) => {
      try {
        const value = await run(input);
        // Not every client accepts a list as structuredContent, so lists are wrapped.
        const structuredContent: Record<string, unknown> = Array.isArray(value)
          ? { result: value }
          : { ...value };
        const text = JSON.stringify(structuredContent);
        return { content: [{ type: 'text', text }], structuredContent };
      } catch (error) {
        log(`${name} failed`, error);
        throw error;
      }
    });
  }

  tool(
    'list_items',
    READ,
    'List items in a view. "next" matches Everdo\'s Next list; "all" is every open item.',
    listQuery,
    (query) => service.listItems(query),
  );
  tool(
    'get_item',
    READ,
    'Get one item with its full note and, for projects and notebooks, its children.',
    z.strictObject({ id: z.string() }),
    ({ id }) => service.get(id),
  );
  tool('list_tags', READ, 'List all areas, labels and contacts.', z.strictObject({}), () =>
    service.tags(),
  );
  tool(
    'sync_status',
    READ,
    'Tell when Everdo last synced with another computer.',
    z.strictObject({}),
    () => ({ mode: syncMode, seconds_since_last_sync: service.secondsSinceLastSync() }),
  );
  tool(
    'capture',
    ADD,
    'Quickly add an action to the inbox.',
    z.strictObject({
      title: z.string(),
      note: z.string().nullish(),
      focused: z.boolean().default(false),
    }),
    ({ title, note, focused }) => service.capture(title, note ?? null, focused),
  );
  tool(
    'create_items',
    ADD,
    'Create actions, projects, notebooks or notes. Actions default to the inbox.',
    z.strictObject({ items: z.array(newItem).min(1), create_missing_tags: createMissingTags }),
    (input) => service.create(input.items, input.create_missing_tags),
  );
  tool(
    'update_items',
    EDIT,
    'Edit or move items. Omitted fields stay unchanged; use `clear` to empty fields.',
    z.strictObject({ updates: z.array(itemUpdate).min(1), create_missing_tags: createMissingTags }),
    (input) => service.update(input.updates, input.create_missing_tags),
  );
  tool(
    'complete_items',
    EDIT,
    'Mark items done, or reopen them with completed=false.',
    z.strictObject({ ids, completed: z.boolean().default(true) }),
    (input) => service.setCompleted(input.ids, input.completed),
  );
  tool(
    'trash_items',
    EDIT,
    "Move items to Everdo's trash. Restore with update_items by setting `list`.",
    z.strictObject({ ids }),
    (input) => service.trash(input.ids),
  );
  return server;
}
