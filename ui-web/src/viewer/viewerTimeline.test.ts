// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";

import { librariesTimeline, TIMELINE_BASE, TimelineStore } from "../library/timeline";
import { cursorPage } from "../testing/entryPages";
import { findEntry, loadedNeighbor, neighbor } from "./viewer";

const { post } = vi.hoisted(() => ({ post: vi.fn() }));
vi.mock("../api/client", async (original) => ({
    ...(await original<typeof import("../api/client")>()),
    api: { POST: post },
}));
afterEach(() => post.mockReset());

const item = (name: string, contentType = "image/png") => ({
    libraryId: "photos",
    entry: {
        path: `/${name}`,
        name,
        kind: "file",
        metadata: { size: 1, readonly: false, contentType },
        file: { archive: false },
    },
    timelineDate: "2025-05-01T00:00:00",
    timelineDateSource: "exif",
});
const reply = (names: string[], cursors: { previous?: string; next?: string } = {}) =>
    cursorPage(
        names.map((name) => item(name, name.endsWith(".mp4") ? "video/mp4" : "image/png")),
        cursors,
    );
const signal = () => new AbortController().signal;

it("finds the opened entry among the loaded entries without paging from the start", async () => {
    post.mockResolvedValueOnce(reply(["b.png", "c.png"], { previous: "p", next: "n" }));
    const store = new TimelineStore(librariesTimeline(["photos"]), { kind: "around", path: "/photos/c.png" });
    const found = await findEntry(store, "/", "photos/c.png", signal());
    expect(found?.index).toBe(TIMELINE_BASE + 1);
    expect(found?.entry.name).toBe("c.png");
    expect(post).toHaveBeenCalledTimes(1);
    expect(await findEntry(store, "/", "photos/missing.png", signal())).toBeUndefined();
    expect(post).toHaveBeenCalledTimes(1);
});

it("moves to newer and older images and videos by reading further", async () => {
    post.mockResolvedValueOnce(reply(["c.png"], { previous: "p", next: "n" }));
    const store = new TimelineStore(librariesTimeline(["photos"]), { kind: "around", path: "/photos/c.png" });
    const opened = await findEntry(store, "/", "photos/c.png", signal());
    const index = opened?.index ?? -1;
    expect(loadedNeighbor(store, index, 1)).toBe("unread");
    expect(loadedNeighbor(store, index, -1)).toBe("unread");

    post.mockResolvedValueOnce(reply(["clip.mp4", "d.png"]));
    expect((await neighbor(store, index, 1, signal()))?.entry.name).toBe("clip.mp4");
    expect(post.mock.calls.at(-1)?.[1].body.page).toMatchObject({ after: "n" });

    post.mockResolvedValueOnce(reply(["a.png", "movie.mp4"], { previous: "p0" }));
    const before = await neighbor(store, index, -1, signal());
    expect(before?.entry.name).toBe("movie.mp4");
    expect(before?.index).toBe(TIMELINE_BASE - 1);
    // 前へ読み足しても、開いている画像の位置は変わらない。
    expect(store.entryAt(index)?.name).toBe("c.png");
});

it("ends at the newest and oldest entries once nothing further remains", async () => {
    post.mockResolvedValueOnce(reply(["only.png"]));
    const store = new TimelineStore(librariesTimeline(["photos"]), { kind: "around", path: "/photos/only.png" });
    const opened = await findEntry(store, "/", "photos/only.png", signal());
    const index = opened?.index ?? -1;
    expect(loadedNeighbor(store, index, 1)).toBeUndefined();
    expect(loadedNeighbor(store, index, -1)).toBeUndefined();
    expect(await neighbor(store, index, 1, signal())).toBeUndefined();
    expect(await neighbor(store, index, -1, signal())).toBeUndefined();
    expect(post).toHaveBeenCalledTimes(1);
});
