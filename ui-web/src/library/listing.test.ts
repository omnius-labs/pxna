// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, createElement, StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import { ApiError } from "../api/client";
import { entryPage } from "../testing/entryPages";
import type { FolderListing } from "./entries";
import {
    folderPageKey,
    folderSearchPageKey,
    type Listing,
    ListingSnapshotChanged,
    type ListingSource,
    refreshLibrary,
    shelfPageKey,
    staleSnapshotPages,
    useListing,
} from "./listing";
import type { EntryFilter, EntryScope } from "./shelves";

// `post` answers `POST /entries`; a folder asks for the capabilities first.
const { post } = vi.hoisted(() => ({ post: vi.fn() }));
vi.mock("../api/client", async (original) => {
    const { FULL_LISTING_CAPABILITIES } = await import("../testing/entryPages");
    return {
        ...(await original<typeof import("../api/client")>()),
        api: { POST: post, GET: async () => FULL_LISTING_CAPABILITIES },
    };
});
afterEach(() => post.mockReset());
const page = (snapshot = "one", count = 1000): FolderListing => ({
    entries: [{ name: "a", path: "/a", kind: "folder", metadata: { size: 1, readonly: false } }],
    totalCount: count,
    offset: 0,
    snapshot,
    truncated: false,
});
const response = ({ entries, offset, totalCount, snapshot }: FolderListing) =>
    entryPage("big", entries, { offset, totalCount, snapshot });

const folderSource: ListingSource = { kind: "folder", libraryId: "big", path: "/" };
async function harness(wanted: number[] = [], strict = false, source: ListingSource = folderSource) {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    const client = new QueryClient();
    const root = createRoot(document.createElement("div"));
    const current: { listing?: Listing } = {};
    function Harness({ wanted, source }: { wanted: number[]; source: ListingSource }) {
        current.listing = useListing(source, { key: "name", order: "asc" }, new Set(wanted));
        return null;
    }
    const render = async (wanted: number[], next: ListingSource = source) => {
        await act(async () =>
            root.render(
                createElement(
                    QueryClientProvider,
                    { client },
                    strict
                        ? createElement(StrictMode, null, createElement(Harness, { wanted, source: next }))
                        : createElement(Harness, { wanted, source: next }),
                ),
            ),
        );
    };
    await render(wanted);
    return {
        client,
        current,
        render,
        dispose: async () => {
            await act(async () => root.unmount());
            client.clear();
        },
    };
}
async function wait(assertion: () => void) {
    await vi.waitFor(async () => {
        await act(async () => {
            await Promise.resolve();
        });
        assertion();
    });
}

it("requests only zero and wanted pages, with offsets from page indexes", async () => {
    post.mockResolvedValue(response(page()));
    const h = await harness([4]);
    try {
        await wait(() => expect(h.current.listing?.pageStatus(4)).toBe("loaded"));
        expect(offsets()).toEqual([800, 0]);
        expect(h.current.listing?.entryAt(800)?.path).toBe("/a");
        expect(h.current.listing?.entryAt(200)).toBeUndefined();
        expect(h.current.listing?.entryAt(1000)).toBeUndefined();
    } finally {
        await h.dispose();
    }
});
const offsets = () => post.mock.calls.map(([, options]) => options.body.page.offset);

/// Takes the body of the last `locate` request that was sent.
function locateBody() {
    const call = post.mock.calls.find(([, options]) => options.body.page.locate !== undefined);
    if (!call) throw new Error("the listing must have sent a locate request");
    return call[1].body;
}

/// Takes the function that asks the server for an Entry, as a real listing does.
function locateRemote(h: { current: { listing?: Listing } }) {
    const locate = h.current.listing?.locateRemote;
    if (!locate) throw new Error("the listing must locate an Entry remotely");
    return locate;
}

const locatedPage = (offset: number, snapshot = "one"): FolderListing => ({
    entries: [{ name: "a", path: "/a", kind: "folder", metadata: { size: 1, readonly: false } }],
    totalCount: 1000,
    offset,
    snapshot,
    truncated: false,
});

it("locates the page of an Entry, files it at its offset, and returns the position", async () => {
    post.mockImplementation((_, options) =>
        options.body.page.locate === undefined
            ? Promise.resolve(response(page()))
            : Promise.resolve(response(locatedPage(400))),
    );
    const h = await harness();
    try {
        await wait(() => expect(h.current.listing).toBeDefined());
        const index = await locateRemote(h)("/a", new AbortController().signal);
        expect(index).toBe(400);
        expect(h.current.listing?.entryAt(400)?.path).toBe("/a");
        const body = locateBody();
        expect(body.scope.locations).toEqual([{ libraryId: "big", path: "/" }]);
        expect(body.page).toEqual({ kind: "offset", locate: { libraryId: "big", path: "/a" }, limit: 200 });
    } finally {
        await h.dispose();
    }
});

it("converts a search Entry's path to the location of the search", async () => {
    post.mockImplementation((_, options) =>
        options.body.page.locate === undefined
            ? Promise.resolve(searchResponse())
            : Promise.resolve(
                  entryPage("b", [{ name: "x.png", path: "/dir/x.png", kind: "file" }], {
                      totalCount: 1000,
                      offset: 200,
                      snapshot: "one",
                  }),
              ),
    );
    const h = await harness([0], false, shelfSource());
    try {
        await wait(() => expect(h.current.listing?.pageStatus(0)).toBe("loaded"));
        const index = await locateRemote(h)("/b/dir/x.png", new AbortController().signal);
        expect(index).toBe(200);
        expect(h.current.listing?.entryAt(200)?.path).toBe("/b/dir/x.png");
        expect(locateBody().page.locate).toEqual({ libraryId: "b", path: "/dir/x.png" });
    } finally {
        await h.dispose();
    }
});

it("locates a Shelf Entry below a location that is not the Library root", async () => {
    post.mockImplementation((_, options) =>
        options.body.page.locate === undefined
            ? Promise.resolve(searchResponse())
            : Promise.resolve(
                  entryPage("a", [{ name: "x.png", path: "/photos/sub/x.png", kind: "file" }], { snapshot: "one" }),
              ),
    );
    const h = await harness(
        [0],
        false,
        shelfSource({ locations: [{ libraryId: "a", path: "/photos" }] }, { query: "x" }),
    );
    try {
        await wait(() => expect(h.current.listing?.pageStatus(0)).toBe("loaded"));
        const index = await locateRemote(h)("/a/photos/sub/x.png", new AbortController().signal);
        expect(index).toBe(0);
        const body = locateBody();
        expect(body.scope.locations).toEqual([{ libraryId: "a", path: "/photos" }]);
        expect(body.page.locate).toEqual({ libraryId: "a", path: "/photos/sub/x.png" });
    } finally {
        await h.dispose();
    }
});

it("returns no position for a NotFound answer", async () => {
    post.mockImplementation((_, options) =>
        options.body.page.locate === undefined
            ? Promise.resolve(response(page()))
            : Promise.reject(new ApiError(404, undefined, "not found")),
    );
    const h = await harness();
    try {
        await wait(() => expect(h.current.listing).toBeDefined());
        await expect(locateRemote(h)("/missing", new AbortController().signal)).resolves.toBeUndefined();
    } finally {
        await h.dispose();
    }
});

it("discards other pages when a located page has another snapshot", async () => {
    let snapshot = "old";
    post.mockImplementation((_, options) => {
        if (options.body.page.locate !== undefined) {
            snapshot = "new";
            return Promise.resolve(response(locatedPage(400, "new")));
        }
        if (options.body.page.offset === 200 && snapshot === "new") return new Promise(() => {});
        return Promise.resolve(response(page(snapshot)));
    });
    const h = await harness([1]);
    try {
        await wait(() => expect(h.current.listing?.pageStatus(1)).toBe("loaded"));
        expect(h.current.listing?.entryAt(200)?.path).toBe("/a");
        const index = await locateRemote(h)("/a", new AbortController().signal);
        expect(index).toBe(400);
        expect(h.current.listing?.snapshot).toBe("new");
        expect(h.current.listing?.entryAt(200)).toBeUndefined();
        expect(h.current.listing?.entryAt(400)?.path).toBe("/a");
    } finally {
        await h.dispose();
    }
});

const shelfSource = (scope: Partial<EntryScope> = {}, filter: EntryFilter = {}): ListingSource => ({
    kind: "shelf",
    scope: {
        locations: [
            { libraryId: "a", path: "/" },
            { libraryId: "b", path: "/" },
        ],
        recursive: true,
        ...scope,
    },
    filter,
});
/// The answer of a Shelf's page: an Entry of Library `b`, with the locations of `cutOff` cut off.
const searchResponse = (snapshot = "one", cutOff = [{ libraryId: "a", path: "/" }], path = "/dir/x.png") =>
    entryPage("b", [{ name: "x.png", path, kind: "file" }], { snapshot, warnings: { cutOffLocations: cutOff } });
it("sends a Shelf's Scope and Filter as they are, and keys paths by Library", async () => {
    post.mockResolvedValue(searchResponse());
    const source = shelfSource({}, { query: "cat", rating: "good", tags: ["trip", "sea"] });
    const h = await harness([0], false, source);
    try {
        await wait(() => expect(h.current.listing?.pageStatus(0)).toBe("loaded"));
        const [route, options] = post.mock.calls[0]!;
        expect(route).toBe("/entries");
        if (source.kind !== "shelf") throw new Error("a Shelf");
        expect(options.body.scope).toEqual(source.scope);
        expect(options.body.filter).toEqual(source.filter);
        expect(options.body.page).toEqual({ kind: "offset", offset: 0, limit: 200 });
        expect(h.current.listing?.entryAt(0)?.path).toBe("/b/dir/x.png");
        expect(h.current.listing?.truncated).toBe(true);
        expect(h.current.listing?.totalCount).toBe(1);
    } finally {
        await h.dispose();
    }
});
it("sends a location that is not the Library root as it is", async () => {
    post.mockResolvedValue(searchResponse());
    const h = await harness(
        [0],
        false,
        shelfSource({ locations: [{ libraryId: "a", path: "/photos" }] }, { query: "x" }),
    );
    try {
        await wait(() => expect(h.current.listing?.pageStatus(0)).toBe("loaded"));
        expect(post.mock.calls[0]![1].body.scope.locations).toEqual([{ libraryId: "a", path: "/photos" }]);
    } finally {
        await h.dispose();
    }
});
it("lists a search in folder view from the folder, keeps Library-relative paths, and never mixes its pages with the folder's", async () => {
    post.mockResolvedValue(response(page()));
    const search = { recursive: true, insideArchives: false, filter: { query: "cat" } };
    const h = await harness([0], false, { ...folderSource, path: "/a", search });
    try {
        await wait(() => expect(h.current.listing?.pageStatus(0)).toBe("loaded"));
        expect(post.mock.calls[0]![1].body.scope).toEqual({
            locations: [{ libraryId: "big", path: "/a" }],
            recursive: true,
            insideArchives: false,
        });
        expect(post.mock.calls[0]![1].body.filter).toEqual({ query: "cat" });
        expect(h.current.listing?.entryAt(0)?.path).toBe("/a");
        const sort = { key: "name", order: "asc" } as const;
        const keys = [
            folderPageKey("big", "/a", sort, 0),
            folderSearchPageKey("big", "/a", search, sort, 0),
            folderSearchPageKey("big", "/a", { ...search, recursive: false }, sort, 0),
            folderSearchPageKey("big", "/a", { ...search, insideArchives: true }, sort, 0),
            folderSearchPageKey("big", "/a", { ...search, filter: { query: "dog" } }, sort, 0),
            folderSearchPageKey("big", "/b", search, sort, 0),
        ].map((key) => JSON.stringify(key));
        expect(new Set(keys).size).toBe(keys.length);
        // A search of the Library is reread with the rest of its listings.
        expect(folderSearchPageKey("big", "/a", search, sort, 0).slice(0, 2)).toEqual(["entries", "big"]);
    } finally {
        await h.dispose();
    }
});
it("keys a page by the whole Scope and Filter so different Shelves never mix", () => {
    const sort = { key: "name", order: "asc" } as const;
    const scope: EntryScope = { locations: [{ libraryId: "a", path: "/" }], recursive: true };
    const keys = [
        shelfPageKey(scope, {}, sort, 0),
        shelfPageKey({ ...scope, locations: [...scope.locations, { libraryId: "b", path: "/" }] }, {}, sort, 0),
        shelfPageKey({ ...scope, locations: [{ libraryId: "a", path: "/x" }] }, {}, sort, 0),
        shelfPageKey({ ...scope, recursive: false }, {}, sort, 0),
        shelfPageKey({ ...scope, insideArchives: true }, {}, sort, 0),
        shelfPageKey(scope, { query: "q" }, sort, 0),
        shelfPageKey(scope, { rating: "good" }, sort, 0),
        shelfPageKey(scope, { rating: "bad" }, sort, 0),
        shelfPageKey(scope, { tags: ["x"] }, sort, 0),
        shelfPageKey(scope, { tags: ["x", "y"] }, sort, 0),
        shelfPageKey(scope, { kinds: ["image"] }, sort, 0),
        folderPageKey("a", "/", sort, 0),
    ].map((key) => JSON.stringify(key));
    expect(new Set(keys).size).toBe(keys.length);
});
it("rereads a Shelf that has a location in a refreshed Library", async () => {
    post.mockResolvedValue(searchResponse("old"));
    const search = await harness([0], false, shelfSource());
    try {
        await wait(() => expect(search.current.listing?.snapshot).toBe("old"));
        post.mockResolvedValue(searchResponse("new"));
        await act(async () => refreshLibrary(search.client, "b"));
        await wait(() => expect(search.current.listing?.snapshot).toBe("new"));
    } finally {
        await search.dispose();
    }
});
it("cancels an unobserved request", async () => {
    post.mockImplementation((_, options) =>
        options.body.page.offset === 0 ? Promise.resolve(response(page())) : new Promise(() => {}),
    );
    const h = await harness([3]);
    try {
        const signal = post.mock.calls.find(([, options]) => options.body.page.offset === 600)?.[1]
            .signal as AbortSignal;
        await h.render([]);
        expect(signal.aborted).toBe(true);
    } finally {
        await h.dispose();
    }
});
it("finds pages of another snapshot", () => {
    expect(
        staleSnapshotPages(
            new Map([
                [0, page("old")],
                [4, page("new")],
            ]),
            "new",
        ),
    ).toEqual([0]);
});
it("discards old pages, updates the count and rereads wanted pages", async () => {
    post.mockResolvedValue(response(page("old")));
    const h = await harness();
    try {
        await wait(() => expect(h.current.listing?.snapshot).toBe("old"));
        post.mockResolvedValue(response(page("new", 1001)));
        await h.render([4]);
        await wait(() => expect(h.current.listing?.pageStatus(0)).toBe("loaded"));
        await wait(() => expect(h.current.listing?.snapshot).toBe("new"));
        expect(h.current.listing?.totalCount).toBe(1001);
        expect(offsets()).toEqual([0, 800, 0]);
    } finally {
        await h.dispose();
    }
});
it("does not automatically retry a failed page on remount, and retries explicitly", async () => {
    post.mockRejectedValue(new Error("failed"));
    const h = await harness();
    try {
        await wait(() => expect(h.current.listing?.pageStatus(0)).toBe("error"));
        await h.render([4]);
        await wait(() => expect(h.current.listing?.pageStatus(4)).toBe("error"));
        expect(offsets().filter((offset) => offset === 0)).toHaveLength(1);
        post.mockResolvedValue(response(page()));
        await act(async () => h.current.listing?.retry(0));
        await wait(() => expect(h.current.listing?.pageStatus(0)).toBe("loaded"));
    } finally {
        await h.dispose();
    }
});
it("resolves explicit loads after reading the page", async () => {
    post.mockResolvedValue(response(page()));
    const h = await harness();
    try {
        await act(async () => {
            await h.current.listing!.loadPages([2], new AbortController().signal);
        });
        expect(h.current.listing?.pageStatus(2)).toBe("loaded");
    } finally {
        await h.dispose();
    }
});
it("rejects explicit loads when the snapshot changes", async () => {
    post.mockResolvedValue(response(page("old")));
    const h = await harness();
    try {
        await wait(() => expect(h.current.listing?.snapshot).toBe("old"));
        post.mockResolvedValue(response(page("new")));
        await act(async () => {
            await expect(h.current.listing!.loadPages([2], new AbortController().signal)).rejects.toBeInstanceOf(
                ListingSnapshotChanged,
            );
        });
    } finally {
        await h.dispose();
    }
});
it("aborts explicit loads and cancels their request", async () => {
    post.mockImplementation((_, options) =>
        options.body.page.offset === 0 ? Promise.resolve(response(page())) : new Promise(() => {}),
    );
    const h = await harness();
    try {
        const controller = new AbortController();
        await act(async () => {
            const loading = h.current.listing!.loadPages([2], controller.signal);
            const rejected = expect(loading).rejects.toMatchObject({ name: "AbortError" });
            controller.abort();
            await rejected;
        });
        // capabilities の共有結果を待つ前に取消済みなら、ページ自体を送らない。
        const requests = post.mock.calls.filter(([, options]) => options.body.page.offset === 400);
        expect(requests.every(([, options]) => options.signal.aborted)).toBe(true);
    } finally {
        await h.dispose();
    }
});

it("starts only one request during StrictMode setup", async () => {
    post.mockResolvedValue(response(page()));
    const h = await harness([], true);
    try {
        await wait(() => expect(h.current.listing?.pageStatus(0)).toBe("loaded"));
        expect(post).toHaveBeenCalledTimes(1);
    } finally {
        await h.dispose();
    }
});

it("フォルダの一覧には検索の条件を付けない", async () => {
    post.mockResolvedValue(response(page()));
    const h = await harness();
    try {
        await wait(() => expect(h.current.listing?.pageStatus(0)).toBe("loaded"));
        expect(post.mock.calls[0]![1].body).toEqual({
            scope: { locations: [{ libraryId: "big", path: "/" }], recursive: false },
            filter: {},
            options: { foldersFirst: true, includeHidden: false },
            sort: "name",
            order: "asc",
            page: { kind: "offset", offset: 0, limit: 200 },
        });
    } finally {
        await h.dispose();
    }
});
it("打ち切りを、打ち切った起点の一覧から知る", async () => {
    post.mockResolvedValue(searchResponse());
    const h = await harness([], false, shelfSource({}, { query: "alpha" }));
    try {
        await wait(() => expect(h.current.listing?.pageStatus(0)).toBe("loaded"));
        expect(post.mock.calls[0]![1].body.filter).toEqual({ query: "alpha" });
        expect(post.mock.calls[0]![1].body.scope.recursive).toBe(true);
        expect(h.current.listing?.truncated).toBe(true);
        post.mockResolvedValue(searchResponse("one", []));
        await h.render([2], shelfSource({}, { query: "alpha" }));
        await wait(() => expect(h.current.listing?.pageStatus(2)).toBe("loaded"));
        expect(h.current.listing?.truncated).toBe(false);
    } finally {
        await h.dispose();
    }
});
it("語を変えると未完了の要求を止め、前の語のページを混ぜない", async () => {
    let finish: ((value: ReturnType<typeof searchResponse>) => void) | undefined;
    const resultFor = (query: string) => entryPage("a", [{ name: "x.png", path: `/${query}`, kind: "file" }]);
    post.mockImplementation((_, options) =>
        options.body.filter.query === "old" && options.body.page.offset === 200
            ? new Promise((done) => {
                  finish = done;
              })
            : Promise.resolve(resultFor(options.body.filter.query)),
    );
    const h = await harness([1], false, shelfSource({ recursive: false }, { query: "old" }));
    try {
        await wait(() => expect(h.current.listing?.entryAt(0)?.path).toBe("/a/old"));
        const previous = h.current.listing;
        const signal = post.mock.calls.find(([, options]) => options.body.page.offset === 200)![1]
            .signal as AbortSignal;
        await h.render([], shelfSource({ recursive: false }, { query: "new" }));
        await wait(() => expect(h.current.listing?.entryAt(0)?.path).toBe("/a/new"));
        expect(signal.aborted).toBe(true);
        expect(h.current.listing).not.toBe(previous);
        await act(async () => finish!(resultFor("old")));
        expect(h.current.listing?.entryAt(200)).toBeUndefined();
        expect(h.current.listing?.entryAt(0)?.path).toBe("/a/new");
    } finally {
        await h.dispose();
    }
});
it("再帰の条件でもストアとページを分ける", async () => {
    post.mockResolvedValue(searchResponse());
    const h = await harness([], false, shelfSource({ recursive: false }, { query: "alpha" }));
    try {
        await wait(() => expect(h.current.listing?.pageStatus(0)).toBe("loaded"));
        const previous = h.current.listing;
        await h.render([], shelfSource({ recursive: true }, { query: "alpha" }));
        await wait(() => expect(h.current.listing?.pageStatus(0)).toBe("loaded"));
        expect(h.current.listing).not.toBe(previous);
        expect(post.mock.calls.map(([, options]) => options.body.scope.recursive)).toEqual([false, true]);
    } finally {
        await h.dispose();
    }
});

it("変更した Library だけを、古い内容を残して読み直し、未表示のページを捨てる", async () => {
    post.mockResolvedValue(response(page("old")));
    const h = await harness();
    try {
        await wait(() => expect(h.current.listing?.snapshot).toBe("old"));
        const other = folderPageKey("other", "/", { key: "name", order: "asc" }, 0);
        const inactive = folderPageKey("big", "/away", { key: "name", order: "asc" }, 0);
        h.client.setQueryData(other, page());
        h.client.setQueryData(inactive, page());
        let finish!: (value: ReturnType<typeof response>) => void;
        post.mockImplementation(
            () =>
                new Promise((resolve) => {
                    finish = resolve;
                }),
        );
        let refreshing!: Promise<void>;
        await act(async () => {
            refreshing = refreshLibrary(h.client, "big");
        });
        expect(h.current.listing?.entryAt(0)?.path).toBe("/a");
        expect(h.current.listing?.snapshot).toBe("old");
        expect(h.client.getQueryData(inactive)).toBeUndefined();
        expect(h.client.getQueryData(other)).toEqual(page());
        await act(async () => {
            finish(response({ ...page("new"), entries: [{ ...page().entries[0]!, path: "/changed" }] }));
            await refreshing;
        });
        await wait(() => expect(h.current.listing?.entryAt(0)?.path).toBe("/changed"));
    } finally {
        await h.dispose();
    }
});
