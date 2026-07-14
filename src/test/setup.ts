import { afterEach, vi } from "vitest";
import { cleanup } from "@testing-library/react";
import "@testing-library/jest-dom/vitest";

class MemoryStorage implements Storage {
  private readonly values = new Map<string, string>();

  get length() {
    return this.values.size;
  }

  clear() {
    this.values.clear();
  }

  getItem(key: string) {
    return this.values.get(key) ?? null;
  }

  key(index: number) {
    return [...this.values.keys()][index] ?? null;
  }

  removeItem(key: string) {
    this.values.delete(key);
  }

  setItem(key: string, value: string) {
    this.values.set(key, String(value));
  }
}

// Node 26 exposes an unusable global localStorage unless a backing file is
// configured, which shadows jsdom's implementation. Install the same isolated
// browser contract on every supported Node runtime without touching that
// warning-producing getter first.
const storage = new MemoryStorage();
Object.defineProperty(globalThis, "localStorage", { configurable: true, value: storage });
Object.defineProperty(window, "localStorage", { configurable: true, value: storage });

// Tauri's native event bridge does not exist in jsdom. A shared mock prevents
// components from creating rejected listener promises after a test has ended.
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => {}),
}));

// Unmount rendered components after each test so renders don't stack across tests.
afterEach(cleanup);
