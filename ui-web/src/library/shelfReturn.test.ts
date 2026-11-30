// @vitest-environment jsdom
import { beforeEach, expect, it, vi } from "vitest";

import { LAST_SHELF_KEY, lastShelfId, rememberShelf, shelfToOpen } from "./shelfReturn";
import type { Shelf, ShelfList } from "./shelves";

beforeEach(() => window.localStorage.clear());

const shelf = (id: string) => ({ id, name: id }) as Shelf;
const list = (ids: string[], defaultShelfId?: string): ShelfList => ({
    shelves: ids.map(shelf),
    ...(defaultShelfId === undefined ? {} : { defaultShelfId }),
});

it("keeps the Shelf last opened per device and reads it back", () => {
    expect(lastShelfId()).toBeUndefined();
    rememberShelf("s2");
    expect(window.localStorage.getItem(LAST_SHELF_KEY)).toBe('{"id":"s2"}');
    expect(lastShelfId()).toBe("s2");
});

it("ignores a saved value of another shape", () => {
    for (const stored of ["abc", "null", "[]", '{"id":3}', '{"id":""}', "{}"]) {
        window.localStorage.setItem(LAST_SHELF_KEY, stored);
        expect(lastShelfId()).toBeUndefined();
    }
});

it("does not throw when the storage cannot be used", () => {
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
        throw new Error("quota");
    });
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
        throw new Error("denied");
    });
    expect(() => rememberShelf("s1")).not.toThrow();
    expect(lastShelfId()).toBeUndefined();
    vi.restoreAllMocks();
});

it("opens the last Shelf if it exists, else the default Shelf, else the first Shelf, else none", () => {
    expect(shelfToOpen(list(["a", "b", "c"], "c"), "b")).toBe("b");
    expect(shelfToOpen(list(["a", "b", "c"], "c"), "gone")).toBe("c");
    expect(shelfToOpen(list(["a", "b", "c"], "c"), undefined)).toBe("c");
    expect(shelfToOpen(list(["a", "b", "c"], "gone"), "gone")).toBe("a");
    expect(shelfToOpen(list(["a", "b"]), undefined)).toBe("a");
    expect(shelfToOpen(list([]), "a")).toBeUndefined();
});

it("reads the saved Shelf when none is given", () => {
    rememberShelf("b");
    expect(shelfToOpen(list(["a", "b"], "a"))).toBe("b");
});
