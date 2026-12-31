/** A failure the caller can act on. Its message is shown to the model verbatim. */
export class EverdoError extends Error {
  override name = 'EverdoError';
}
