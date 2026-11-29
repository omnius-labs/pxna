// @vitest-environment jsdom
import { QueryClient } from "@tanstack/react-query";
import { afterEach, expect, it, vi } from "vitest";
import { ApiError } from "../api/client";
import { answered, entryPage, summaryPage } from "../testing/entryPages";
import { type Entry, fetchListingPage } from "./entries";
import { folderListingStore } from "./listing";
import { selectionBytes, selectionItem, selectionValue } from "./selection";

// `list` answers `POST /entries`, `details` answers `POST /entries/metadata`, and `get` answers the capabilities.
const { get, list, details } = vi.hoisted(() => ({ get: vi.fn(), list: vi.fn(), details: vi.fn() }));
vi.mock("../api/client", async (original) => ({
    ...(await original<typeof import("../api/client")>()),
    api: {
        GET: get,
        POST: (route: string, options: never) => {
            if (route === "/entries") return list(route, options);
            if (route === "/entries/metadata") return details(route, options);
            throw new Error(route);
        },
    },
}));
const cleanups: (() => void)[] = [];
afterEach(() => {
    for (const stop of cleanups.splice(0)) stop();
    get.mockReset();
    list.mockReset();
    details.mockReset();
});
const caps = { summaryListing: true, entryDetails: true, childProbes: false };
function page(snapshot = "one", offset = 0, kind = "file") {
    return summaryPage("test", [{ path: `/f${offset}`, name: `f${offset}`, kind, archive: false }], {
        offset,
        totalCount: 600,
        snapshot,
    });
}
/// A page of the full listing, which carries the Entries with their metadata.
const fullPage = (entries: Entry[]) => entryPage("test", entries, { totalCount: 600, snapshot: "one" });
/// The answer of the details of one place.
const detail = (result: { path: string; detail?: Entry; error?: string }) =>
    answered({ items: [{ libraryId: "test", ...result }] });
function full(path = "/f0"): Entry {
    return { path, name: path.slice(1), kind: "file", metadata: { size: 42, readonly: false } };
}
function harness(wanted = [0], tree = false) {
    const client = new QueryClient();
    client.setQueryData(["capabilities"], caps);
    const store = folderListingStore(client, "test", "/", { key: "name", order: "asc" }, tree);
    const owner = {};
    cleanups.push(() => {
        store.release(owner);
        client.clear();
    });
    store.setWanted(owner, new Set(wanted));
    return { client, store, owner };
}

it("名前を先に表示し、詳細の到着で位置とsnapshotを変えない", async () => {
    list.mockResolvedValue(page());
    let resolve!: (value: unknown) => void;
    details.mockImplementation(
        () =>
            new Promise((done) => {
                resolve = done;
            }),
    );
    const { store } = harness();
    await vi.waitFor(() => expect(details).toHaveBeenCalledTimes(1));
    const entry = store.entryAt(0)!;
    expect(entry.name).toBe("f0");
    expect(entry.metadata).toBeUndefined();
    const selected = selectionItem(entry, false);
    expect(selected.readonly).toBe(true);
    expect(selectionBytes({ items: new Map([[entry.path, selectionValue(selected)]]), anchor: 0 })).toBeUndefined();
    resolve(detail({ path: "/f0", detail: full() }));
    await vi.waitFor(() => expect(store.entryAt(0)?.metadata?.size).toBe(42));
    expect(store.snapshot).toBe("one");
    expect(store.locate("/f0")).toBe(0);
    expect(selectionItem(store.entryAt(0)!, false).readonly).toBe(false);
    expect(list.mock.calls.every(([, options]) => options.body.options.fields === "summary")).toBe(true);
});

it("詳細の部分失敗を未知の属性として残し、旧一覧へ戻さない", async () => {
    list.mockResolvedValue(page());
    details.mockResolvedValue(detail({ path: "/f0", error: "NotFound" }));
    const { store } = harness();
    await vi.waitFor(() => expect(store.entryAt(0)?.detailError).toBe("NotFound"));
    expect(store.entryAt(0)?.metadata).toBeUndefined();
    expect(list).toHaveBeenCalledTimes(1);
});

it("可視範囲から外れた詳細を取り消し、遅い応答を混ぜない", async () => {
    list.mockImplementation((_, options) => page("one", options.body.page.offset));
    let resolve!: (value: unknown) => void;
    details.mockImplementation(
        () =>
            new Promise((done) => {
                resolve = done;
            }),
    );
    const { store, owner } = harness();
    await vi.waitFor(() => expect(details).toHaveBeenCalledTimes(1));
    const signal = details.mock.calls[0]![1].signal as AbortSignal;
    store.setWanted(owner, new Set([1]));
    expect(signal.aborted).toBe(true);
    resolve(detail({ path: "/f0", detail: full() }));
    await vi.waitFor(() => expect(details).toHaveBeenCalledTimes(2));
    expect(store.entryAt(0)?.metadata).toBeUndefined();
});

it("snapshotを更新した後に古い詳細が到着しても採用しない", async () => {
    list.mockResolvedValue(page());
    let resolve!: (value: unknown) => void;
    details
        .mockImplementationOnce(
            () =>
                new Promise((done) => {
                    resolve = done;
                }),
        )
        .mockResolvedValue(detail({ path: "/f0", detail: { ...full(), metadata: { size: 99, readonly: true } } }));
    const { store } = harness();
    await vi.waitFor(() => expect(details).toHaveBeenCalledTimes(1));
    list.mockResolvedValue(page("two"));
    await store.refresh();
    resolve(detail({ path: "/f0", detail: full() }));
    await vi.waitFor(() => expect(store.entryAt(0)?.metadata?.size).toBe(99));
    expect(store.snapshot).toBe("two");
});

it("ツリーは名前だけを読み、メニューなどの対象を指定してから詳細を読む", async () => {
    list.mockResolvedValue(page());
    details.mockResolvedValue(detail({ path: "/f0", detail: full() }));
    const { store } = harness([0], true);
    await vi.waitFor(() => expect(store.pageStatus(0)).toBe("loaded"));
    expect(details).not.toHaveBeenCalled();
    const owner = {};
    store.setDetailPriority(owner, ["/f0"]);
    cleanups.push(() => store.releaseDetailPriority(owner));
    await vi.waitFor(() => expect(store.entryAt(0)?.metadata?.size).toBe(42));
});

it("種別が変わった詳細では並びを直接変えず、一覧を更新する", async () => {
    list.mockResolvedValueOnce(page()).mockResolvedValue(page("two", 0, "folder"));
    details.mockResolvedValue(detail({ path: "/f0", detail: { ...full(), kind: "folder" } }));
    const { store } = harness();
    await vi.waitFor(() => expect(store.snapshot).toBe("two"));
    expect(store.entryAt(0)?.kind).toBe("folder");
    expect(list).toHaveBeenCalledTimes(2);
});

it.each([404, 405, 501])("capabilitiesの%dだけを旧daemonとして扱う", async (status) => {
    const client = new QueryClient();
    cleanups.push(() => client.clear());
    get.mockResolvedValue({ response: new Response(null, { status }) });
    list.mockResolvedValue(fullPage([full()]));
    const result = await fetchListingPage(client, "test", "/", 0, {}, new AbortController().signal);
    expect(result.summary).toBeUndefined();
    expect(result.entries[0]?.metadata?.size).toBe(42);
    expect(list.mock.calls[0]?.[1].body.options.fields).toBeUndefined();
});

it.each([401, 403, 500])("capabilitiesの%dではfallbackせず失敗を伝える", async (status) => {
    const client = new QueryClient();
    cleanups.push(() => client.clear());
    get.mockResolvedValue({ response: new Response(null, { status }) });
    await expect(fetchListingPage(client, "test", "/", 0, {}, new AbortController().signal)).rejects.toBeInstanceOf(
        ApiError,
    );
    expect(get).toHaveBeenCalledTimes(1);
    expect(list).not.toHaveBeenCalled();
});

it("提供済みの軽量一覧が404でも旧APIへ戻さない", async () => {
    const client = new QueryClient();
    client.setQueryData(["capabilities"], caps);
    cleanups.push(() => client.clear());
    list.mockResolvedValue({ response: new Response(null, { status: 404 }) });
    await expect(fetchListingPage(client, "test", "/", 0, {}, new AbortController().signal)).rejects.toBeInstanceOf(
        ApiError,
    );
    expect(list).toHaveBeenCalledTimes(1);
});

it.each([{ sort: "size" as const }, { sort: "modified_at" as const }, { recursive: true }])(
    "metadataが必要な条件は従来経路を使う %j",
    async (options) => {
        const client = new QueryClient();
        cleanups.push(() => client.clear());
        list.mockResolvedValue(fullPage([full()]));
        await fetchListingPage(client, "test", "/", 0, options, new AbortController().signal);
        expect(get).not.toHaveBeenCalled();
        expect(list).toHaveBeenCalledTimes(1);
        expect(list.mock.calls[0]?.[1].body.options.fields).toBeUndefined();
    },
);

it("詳細だけを再試行し、同じ一覧のsnapshotと位置を維持する", async () => {
    list.mockResolvedValue(page());
    details
        .mockResolvedValueOnce(detail({ path: "/f0", error: "NotFound" }))
        .mockResolvedValue(detail({ path: "/f0", detail: full() }));
    const { store } = harness();
    await vi.waitFor(() => expect(store.entryAt(0)?.detailError).toBe("NotFound"));
    store.retryDetails(["/f0"]);
    await vi.waitFor(() => expect(store.entryAt(0)?.metadata?.size).toBe(42));
    expect(store.snapshot).toBe("one");
    expect(store.locate("/f0")).toBe(0);
    expect(list).toHaveBeenCalledTimes(1);
    expect(details).toHaveBeenCalledTimes(2);
});
