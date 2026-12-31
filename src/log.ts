/** stdout carries the MCP protocol, so logs go to stderr. */
export function log(message: string, error?: unknown): void {
  // Only the stack: printing the error itself would add pages of bundled source code.
  const details = error instanceof Error ? `: ${error.stack}` : '';
  console.error(`${new Date().toISOString()} ${message}${details}`);
}
