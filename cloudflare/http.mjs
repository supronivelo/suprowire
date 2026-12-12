export const headers = { "cache-control": "no-store", "x-content-type-options": "nosniff" };
export const binary = "application/octet-stream";

export function failure(status, code, message) {
  return Response.json({ error: { code, message } }, { status, headers });
}

export async function readBody(req, type, limit, timeoutMs = type === binary ? 120000 : 30000) {
  const mime = req.headers.get("content-type")?.split(";", 1)[0].trim().toLowerCase();
  if (mime !== type || req.headers.has("content-encoding")) {
    throw failure(415, "unsupported_type", "Send an uncompressed " + type + " body.");
  }
  const tooLarge = () => failure(413, "too_large", "Request exceeds the size limit.");
  const length = req.headers.get("content-length");
  if (length !== null && Number(length) > limit) throw tooLarge();
  if (!req.body) return new Uint8Array();
  const bytes = new Uint8Array(length === null ? limit : Number(length));
  const reader = req.body.getReader();
  let expired = false;
  const timer = setTimeout(() => {
    expired = true;
    // Do not wait for a stalled upstream to acknowledge cancellation.
    void reader.cancel().catch(() => {});
  }, timeoutMs);
  try {
    let offset = 0;
    while (true) {
      const { done, value } = await reader.read();
      if (expired) throw failure(408, "timeout", "Request timed out.");
      if (done) break;
      if (offset + value.length > bytes.length) {
        void reader.cancel().catch(() => {});
        throw tooLarge();
      }
      bytes.set(value, offset);
      offset += value.length;
    }
    if (length !== null && offset !== bytes.length) {
      throw failure(400, "invalid_arguments", "Incomplete request body.");
    }
    return bytes.subarray(0, offset);
  } finally {
    clearTimeout(timer);
    reader.releaseLock();
  }
}
