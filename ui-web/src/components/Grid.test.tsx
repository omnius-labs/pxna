// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { ImageWants } from "../images/wants";
import { type Entry, entryPlace, type FolderListing } from "../library/entries";
import type { ListingSource } from "../library/listing";
import { emptySelection } from "../library/selection";
import { CROSS_LIBRARY_SCOPE, entryAddress } from "../location";
import { entryPage } from "../testing/entryPages";
import { stubResizeObserver } from "../testing/preferences";
import { Grid } from "./Grid";

// `post` answers `POST /entries`; a folder asks for the capabilities first.
const mock = vi.hoisted(() => ({ post: vi.fn(), first: 0, last: 2 }));
vi.mock("../api/client", async (original) => {
    const { FULL_LISTING_CAPABILITIES } = await import("../testing/entryPages");
    return {
        ...(await original<typeof import("../api/client")>()),
        api: { POST: mock.post, GET: async () => FULL_LISTING_CAPABILITIES },
    };
});
const offsets = () => mock.post.mock.calls.map(([, options]) => options.body.page.offset);
vi.mock("@tanstack/react-virtual", () => ({
    useVirtualizer: (options: { count: number; estimateSize: () => number }) => ({
        range: { startIndex: mock.first, endIndex: mock.last },
        scrollDirection: null,
        measure: () => {},
        scrollToIndex: () => {},
        getTotalSize: () => options.count * options.estimateSize(),
        getVirtualItems: () =>
            Array.from({ length: mock.last - mock.first + 1 }, (_, offset) => ({
                index: mock.first + offset,
                key: mock.first + offset,
                start: (mock.first + offset) * options.estimateSize(),
                size: options.estimateSize(),
            })),
    }),
}));

it("reserves the full height and shows unread frames while requesting only visible pages", async () => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    mock.first = 0;
    mock.last = 2;
    mock.post.mockImplementation((_, options) =>
        options.body.page.offset === 0
            ? Promise.resolve(
                  entryPage(
                      "big",
                      Array.from({ length: 200 }, (_, i) => ({
                          name: `f${i}`,
                          path: `/f${i}`,
                          kind: "file",
                          metadata: { size: 0, readonly: false },
                      })),
                      { totalCount: 2500, snapshot: "one" },
                  ),
              )
            : new Promise(() => {}),
    );
    const restore = stubResizeObserver();
    const client = new QueryClient();
    const host = document.createElement("div");
    const root = createRoot(host);
    const render = async () => {
        await act(async () =>
            root.render(
                <QueryClientProvider client={client}>
                    <Grid
                        source={{ kind: "folder", libraryId: "big", path: "/" }}
                        tileSize={3}
                        shape="crop"
                        narrow={false}
                        sort={{ key: "name", order: "asc" }}
                        selection={emptySelection}
                        onSelectionChange={() => {}}
                        onTotal={() => {}}
                        onProgress={() => {}}
                        onOpen={() => {}}
                    />
                </QueryClientProvider>,
            ),
        );
    };
    try {
        await render();
        await vi.waitFor(async () => {
            await act(async () => {
                await Promise.resolve();
            });
            expect(host.querySelector("[role=listbox]")).not.toBeNull();
        });
        expect((host.querySelector("[role=listbox] > div") as HTMLElement).style.height).toBe("92500px");
        expect(offsets()).toEqual([0]);
        mock.first = 2497;
        mock.last = 2499;
        await render();
        expect(host.querySelectorAll("[data-placeholder]")).toHaveLength(3);
        expect(offsets()).toEqual([0, 2400]);
    } finally {
        await act(async () => root.unmount());
        client.clear();
        restore();
        mock.post.mockReset();
    }
});

const searchEntries: Entry[] = ["/base/gamma.txt", "/base/deep/delta.txt"].map((path) => ({
    path,
    name: path.split("/").at(-1)!,
    kind: "file",
    metadata: { size: 0, readonly: false },
}));
const searchSource = (recursive: boolean, query = "txt"): ListingSource => ({
    kind: "shelf",
    scope: { locations: [{ libraryId: "search", path: "/base" }], recursive },
    filter: { query },
});
const placeUnder = (entry: Entry) =>
    entryPlace("/base", { ...entry, path: entryAddress(CROSS_LIBRARY_SCOPE, entry.path).path });
const searchLocation = { libraryId: "search", path: "/base" };
/// 検索の応答。Entry は Library の id を添える。
const searchPage = (entries: Entry[], totalCount: number, snapshot: string, truncated: boolean, indexed?: boolean) =>
    entryPage("search", entries, {
        totalCount,
        snapshot,
        warnings: {
            cutOffLocations: truncated ? [searchLocation] : [],
            walkedLocations: indexed === false ? [searchLocation] : [],
        },
    });
const folderAnswer = (data: FolderListing, libraryId: string) =>
    entryPage(libraryId, data.entries, { totalCount: data.totalCount, offset: data.offset, snapshot: data.snapshot });
async function searchHarness(
    source: ListingSource,
    data: ReturnType<typeof searchPage> | null,
    place?: (entry: Entry) => string,
    expectIndex = false,
) {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    mock.first = 0;
    mock.last = 2;
    mock.post.mockImplementation(() => (data === null ? new Promise(() => {}) : Promise.resolve(data)));
    const restore = stubResizeObserver();
    const client = new QueryClient();
    const host = document.createElement("div");
    const root = createRoot(host);
    await act(async () =>
        root.render(
            <QueryClientProvider client={client}>
                <Grid
                    source={source}
                    place={place}
                    expectIndex={expectIndex}
                    tileSize={3}
                    shape="crop"
                    narrow={false}
                    sort={{ key: "name", order: "asc" }}
                    selection={emptySelection}
                    onSelectionChange={() => {}}
                    onTotal={() => {}}
                    onProgress={() => {}}
                    onOpen={() => {}}
                />
            </QueryClientProvider>,
        ),
    );
    if (data)
        await vi.waitFor(async () => {
            await act(async () => {
                await Promise.resolve();
            });
            expect(host.textContent).not.toContain("Loading");
            expect(host.textContent).not.toContain("Searching");
        });
    return {
        host,
        dispose: async () => {
            await act(async () => root.unmount());
            client.clear();
            restore();
            mock.post.mockReset();
        },
    };
}
it.each([true, false])("グリッドは配下の検索のときだけ名前の下に場所を出す %s", async (recursive) => {
    const h = await searchHarness(
        searchSource(recursive),
        searchPage(searchEntries, 2, "search", false),
        recursive ? placeUnder : undefined,
    );
    try {
        const tiles = [...h.host.querySelectorAll("[role=option]")];
        expect(tiles[0]!.querySelector('[title="."]')?.textContent).toBe(recursive ? "." : undefined);
        expect(tiles[1]!.querySelector('[title="deep"]')?.textContent).toBe(recursive ? "deep" : undefined);
        expect((h.host.querySelector("[role=listbox] > div") as HTMLElement).style.height).toBe(
            recursive ? "114px" : "74px",
        );
        expect(h.host.querySelector('[role="status"]')).toBeNull();
    } finally {
        await h.dispose();
    }
});
it.each([true, false])("グリッドは配下の最初のページだけ検索中と示す %s", async (recursive) => {
    const h = await searchHarness(searchSource(recursive), null, recursive ? placeUnder : undefined);
    try {
        expect(h.host.textContent).toBe(recursive ? "Searching…" : "Loading…");
    } finally {
        await h.dispose();
    }
});
it.each([false, true])("グリッドは検索の 0 件と打ち切りを示す %s", async (truncated) => {
    const h = await searchHarness(searchSource(true, "missing"), searchPage([], 0, "empty", truncated), placeUnder);
    try {
        expect(h.host.textContent).toContain("No matching items.");
        expect(h.host.querySelector('[role="status"]')?.textContent).toBe(
            truncated ? "Showing part of the results. Move the locations deeper and search again." : undefined,
        );
    } finally {
        await h.dispose();
    }
});
it("グリッドは 0 件の通常の一覧を空のフォルダと示す", async () => {
    const h = await searchHarness(
        { kind: "folder", libraryId: "search", path: "/base" },
        folderAnswer({ entries: [], totalCount: 0, offset: 0, snapshot: "empty", truncated: false }, "search"),
    );
    try {
        expect(h.host.textContent).toBe("This folder is empty.");
    } finally {
        await h.dispose();
    }
});
it.each([
    ["the index did not answer a search it should", true, false, true],
    ["the index answered", true, true, false],
    ["the search is one that walks by design", false, false, false],
])("the grid shows the index notice only when %s", async (_, expectIndex, indexed, shown) => {
    const h = await searchHarness(
        searchSource(true),
        searchPage(searchEntries, 2, "search", false, indexed),
        placeUnder,
        expectIndex,
    );
    try {
        const notice = "The index is being built, so the results may be incomplete.";
        expect(h.host.textContent?.includes(notice)).toBe(shown);
    } finally {
        await h.dispose();
    }
});
it("the grid shows the index notice with the empty result too", async () => {
    const h = await searchHarness(
        searchSource(true, "missing"),
        searchPage([], 0, "empty", false, false),
        placeUnder,
        true,
    );
    try {
        expect(h.host.textContent).toContain("The index is being built");
        expect(h.host.textContent).toContain("No matching items.");
    } finally {
        await h.dispose();
    }
});
it("グリッドは結果があるときも打ち切りを示す", async () => {
    const h = await searchHarness(searchSource(true), searchPage(searchEntries, 2, "search", true), placeUnder);
    try {
        expect(h.host.querySelector('[role="status"]')?.textContent).toContain("Move the locations deeper");
    } finally {
        await h.dispose();
    }
});

it("only wants visible folder/archive thumbnails while retaining image/video prefetch", async () => {
    const spy = vi.spyOn(ImageWants.prototype, "setWanted").mockImplementation(() => {});
    const data: FolderListing = {
        entries: Array.from({ length: 60 }, (_, i) => ({
            name: i % 4 === 0 ? `d${i}` : i % 4 === 1 ? `a${i}.zip` : i % 4 === 2 ? `i${i}.png` : `v${i}.mp4`,
            path: `/item${i}`,
            kind: i % 4 === 0 ? ("folder" as const) : ("file" as const),
            file: i % 4 === 1 ? { archive: true } : undefined,
        })),
        totalCount: 60,
        offset: 0,
        snapshot: "visible-thumbnails",
        truncated: false,
    };
    const h = await searchHarness(
        { kind: "folder", libraryId: "visible-thumbnails", path: "/" },
        folderAnswer(data, "visible-thumbnails"),
    );
    try {
        const last = spy.mock.calls.at(-1);
        if (!last?.[1]) throw new Error("thumbnail demand missing");
        const wanted = last[0];
        const delayed = last[1];
        const visible = new Set(
            [...h.host.querySelectorAll("[role=option][data-index]")].map((tile) =>
                Number((tile as HTMLElement).dataset.index),
            ),
        );
        expect(delayed.size).toBeGreaterThan(0);
        for (const path of delayed) expect(visible.has(Number(path.replace("/item", "")))).toBe(true);
        expect([...wanted.keys()].some((path) => !visible.has(Number(path.replace("/item", ""))))).toBe(true);
        for (const path of wanted.keys()) {
            const i = Number(path.replace("/item", ""));
            if (i % 4 <= 1) expect(delayed.has(path)).toBe(true);
        }
    } finally {
        await h.dispose();
        spy.mockRestore();
    }
});
