const MAX_COVER_URL_LEN = 512;

export const ALLOWED_COVER_HOSTS: ReadonlySet<string> = new Set([
  "i.ytimg.com",
  "i9.ytimg.com",
  "img.youtube.com",
  "i.scdn.co",
  "image-cdn-ak.spotifycdn.com",
  "image-cdn-fa.spotifycdn.com",
  "i1.sndcdn.com",
  "i2.sndcdn.com",
  "i3.sndcdn.com",
  "i4.sndcdn.com",
  "a1.sndcdn.com",
  "lh3.googleusercontent.com",
]);

const CONTROL_CHAR_RE = /[\u0000-\u001f\u007f]/;

export function sanitizeCoverUrl(raw: string | null | undefined): string | null {
  if (!raw || CONTROL_CHAR_RE.test(raw)) {
    return null;
  }

  const trimmed = raw.trim();
  if (!trimmed || trimmed.length > MAX_COVER_URL_LEN) {
    return null;
  }

  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return null;
  }

  if (parsed.protocol !== "https:") {
    return null;
  }
  if (parsed.username !== "" || parsed.password !== "") {
    return null;
  }
  if (parsed.port !== "") {
    return null;
  }

  const host = parsed.hostname.toLowerCase();
  if (!ALLOWED_COVER_HOSTS.has(host)) {
    return null;
  }

  const normalized = parsed.toString();
  if (normalized.length > MAX_COVER_URL_LEN) {
    return null;
  }

  return normalized;
}
