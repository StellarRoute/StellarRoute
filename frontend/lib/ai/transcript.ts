export interface TranscriptMessage {
  role: string;
  content: string;
  [key: string]: unknown;
}

export interface Transcript {
  messages: TranscriptMessage[];
  [key: string]: unknown;
}

const STORAGE_KEY = 'stellarroute:ai:transcript';

/** Maximum number of recent messages persisted to browser storage. */
export const MAX_PERSISTED_MESSAGES = 50;

/** Maximum serialized byte size persisted to browser storage. */
export const MAX_PERSISTED_BYTES = 64 * 1024;

function getStorage(): Storage | null {
  try {
    if (typeof window === 'undefined' || !window.localStorage) {
      return null;
    }
    return window.localStorage;
  } catch {
    return null;
  }
}

function byteLength(value: string): number {
  if (typeof TextEncoder !== 'undefined') {
    return new TextEncoder().encode(value).length;
  }
  return value.length;
}

/**
 * Bound a transcript to the most recent intact messages while preserving
 * chronological order and keeping the serialized payload within limits.
 */
export function boundTranscript(
  transcript: Transcript,
  maxMessages: number = MAX_PERSISTED_MESSAGES,
  maxBytes: number = MAX_PERSISTED_BYTES,
): Transcript {
  const messages = Array.isArray(transcript.messages) ? transcript.messages : [];
  const recent = messages.slice(-Math.max(0, maxMessages));

  let bounded = { ...transcript, messages: recent };
  let serialized = JSON.stringify(bounded);

  while (bounded.messages.length > 0 && byteLength(serialized) > maxBytes) {
    bounded = { ...bounded, messages: bounded.messages.slice(1) };
    serialized = JSON.stringify(bounded);
  }

  return bounded;
}

export function saveTranscript(transcript: Transcript): void {
  const storage = getStorage();
  if (!storage) {
    return;
  }

  const bounded = boundTranscript(transcript);
  try {
    storage.setItem(STORAGE_KEY, JSON.stringify(bounded));
  } catch {
    // Storage quota exceeded; avoid leaving a stale transcript as the only copy.
    try {
      storage.removeItem(STORAGE_KEY);
    } catch {
      // Ignore storage errors.
    }
  }
}

export function loadTranscript(): Transcript | null {
  const storage = getStorage();
  if (!storage) {
    return null;
  }

  try {
    const raw = storage.getItem(STORAGE_KEY);
    if (!raw) {
      return null;
    }
    const parsed = JSON.parse(raw) as Transcript;
    if (!parsed || !Array.isArray(parsed.messages)) {
      return null;
    }
    return parsed;
  } catch {
    return null;
  }
}

export function clearTranscript(): void {
  const storage = getStorage();
  if (!storage) {
    return;
  }

  try {
    storage.removeItem(STORAGE_KEY);
  } catch {
    // Ignore storage errors.
  }
}
