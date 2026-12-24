import {
  boundTranscript,
  clearTranscript,
  loadTranscript,
  MAX_PERSISTED_BYTES,
  MAX_PERSISTED_MESSAGES,
  saveTranscript,
  type Transcript,
} from './transcript';

function createStorage(): Storage {
  const store = new Map<string, string>();
  return {
    get length() {
      return store.size;
    },
    clear: () => store.clear(),
    getItem: (key: string) => store.get(key) ?? null,
    key: (index: number) => Array.from(store.keys())[index] ?? null,
    removeItem: (key: string) => {
      store.delete(key);
    },
    setItem: (key: string, value: string) => {
      store.set(key, value);
    },
  };
}

describe('transcript persistence', () => {
  beforeEach(() => {
    Object.defineProperty(window, 'localStorage', {
      value: createStorage(),
      configurable: true,
    });
  });

  it('bounds a long transcript to the most recent messages in order', () => {
    const messages = Array.from({ length: MAX_PERSISTED_MESSAGES + 25 }, (_, i) => ({
      role: i % 2 === 0 ? 'user' : 'assistant',
      content: `message-${i}`,
    }));

    saveTranscript({ messages });
    const loaded = loadTranscript();

    expect(loaded).not.toBeNull();
    expect(loaded!.messages).toHaveLength(MAX_PERSISTED_MESSAGES);
    expect(loaded!.messages[0].content).toBe(`message-25`);
    expect(loaded!.messages[loaded!.messages.length - 1].content).toBe(
      `message-${MAX_PERSISTED_MESSAGES + 24}`,
    );
  });

  it('keeps serialized data within the byte limit', () => {
    const messages = Array.from({ length: 20 }, (_, i) => ({
      role: 'assistant',
      content: 'x'.repeat(10_000) + i,
    }));

    const bounded = boundTranscript({ messages });
    const serialized = JSON.stringify(bounded);

    expect(new TextEncoder().encode(serialized).length).toBeLessThanOrEqual(
      MAX_PERSISTED_BYTES,
    );
    expect(bounded.messages.length).toBeGreaterThan(0);
    expect(bounded.messages[bounded.messages.length - 1].content).toContain('19');
  });

  it('clears the persisted transcript', () => {
    saveTranscript({ messages: [{ role: 'user', content: 'hello' }] });
    expect(loadTranscript()).not.toBeNull();

    clearTranscript();
    expect(loadTranscript()).toBeNull();
  });
});
