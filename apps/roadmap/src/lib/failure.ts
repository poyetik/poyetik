/**
 * Describes why an operation on a file failed, for a message that already names the file:
 * a system error by its stable code (`ENOENT`, `EACCES`, `ERR_ENCODING_INVALID_ENCODED_DATA`),
 * since Node's sentence repeats the path and may change; anything else by its message.
 */
export function failure(error: unknown): string {
  if (error instanceof Error) {
    return "code" in error && typeof error.code === "string" ? error.code : error.message;
  }
  return String(error);
}
