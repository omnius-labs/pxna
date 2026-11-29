// @vitest-environment jsdom
import { QueryClient, QueryObserver } from "@tanstack/react-query";
import { afterEach, describe, expect, it, vi } from "vitest";
import { entryPage } from "../testing/entryPages";
import { childFoldersQuery, type Entry, entryPlace, type FolderListing } from "./entries";
import { refreshLibrary } from "./listing";

const { post } = vi.hoisted(() => ({ post: vi.fn() }));
vi.mock("../api/client", async (importOriginal) => ({
    ...(await importOriginal<typeof import("../api/client")>()),
    api: { POST: post },
}));

function entry(name: string): Entry {
    return { path: `/${name}`, name, kind: "folder", metadata: { size: 0, readonly: false } };
}

const answer = ({ entries, offset, totalCount, snapshot }: FolderListing) =>
    entryPage("photos", entries, { offset, totalCount, snapshot });

function mockPages(pages: FolderListing[]) {
    for (const page of pages) post.mockResolvedValueOnce(answer(page));
}

const offsets = () => post.mock.calls.map(([, options]) => options.body.page.offset);

afterEach(() => post.mockReset());

describe("tree listing pages", () => {
    it("reads every tree page with the accumulated offset", async () => {
        mockPages([
            { entries: [entry("a")], totalCount: 3, offset: 0, snapshot: "one", truncated: false },
            { entries: [entry("b"), entry("c")], totalCount: 3, offset: 1, snapshot: "one", truncated: false },
        ]);
        const client = new QueryClient();
        const result = await client.fetchQuery(childFoldersQuery("photos", "/"));
        expect(result.map((entry) => entry.name)).toEqual(["a", "b", "c"]);
        expect(offsets()).toEqual([0, 1]);
        expect(post.mock.calls[0]?.[0]).toBe("/entries");
        client.clear();
    });

    it("restarts tree traversal when a later page has a different snapshot", async () => {
        mockPages([
            { entries: [entry("old-a")], totalCount: 2, offset: 0, snapshot: "old", truncated: false },
            { entries: [entry("new-b")], totalCount: 2, offset: 1, snapshot: "new", truncated: false },
            { entries: [entry("new-a")], totalCount: 2, offset: 0, snapshot: "new", truncated: false },
            { entries: [entry("new-b")], totalCount: 2, offset: 1, snapshot: "new", truncated: false },
        ]);
        const client = new QueryClient();
        const result = await client.fetchQuery(childFoldersQuery("photos", "/"));
        expect(result.map((entry) => entry.name)).toEqual(["new-a", "new-b"]);
        expect(offsets()).toEqual([0, 1, 0, 1]);
        client.clear();
    });
});

it.each([
    ["/a", "/a/f.png", "."],
    ["/a", "/a/b/c/f.png", "b/c"],
    ["/", "/a/f.png", "a"],
    ["/", "/f.png", "."],
])("起点から親フォルダの場所を求める %s %s", (base, path, expected) => {
    expect(entryPlace(base, { ...entry("f.png"), path })).toBe(expected);
});

it("変更後は表示中のツリーだけを再取得する", async () => {
    const client = new QueryClient();
    const options = childFoldersQuery("photos", "/");
    post.mockResolvedValue(
        answer({ entries: [entry("old")], totalCount: 1, offset: 0, snapshot: "one", truncated: false }),
    );
    const observer = new QueryObserver(client, options);
    const stop = observer.subscribe(() => {});
    try {
        await observer.refetch();
        client.setQueryData(childFoldersQuery("other", "/").queryKey, [entry("other")]);
        post.mockResolvedValue(
            answer({ entries: [entry("new")], totalCount: 1, offset: 0, snapshot: "two", truncated: false }),
        );
        await refreshLibrary(client, "photos");
        expect(client.getQueryData(options.queryKey)?.[0]?.name).toBe("new");
        expect(client.getQueryData(childFoldersQuery("other", "/").queryKey)).toEqual([entry("other")]);
    } finally {
        stop();
        observer.destroy();
        client.clear();
    }
});
