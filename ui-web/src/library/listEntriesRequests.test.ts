// The requests that the listings send to `listEntries`, checked against the contract.
import { QueryClient } from "@tanstack/react-query";
import { afterEach, expect, it, vi } from "vitest";
import { fetchEntryDetails, fetchFolderPage, fetchFolderSearchPage, fetchListingPage, fetchShelfPage } from "./entries";
import { librariesTimeline, locationLibraries, refreshTimeline, TimelineStore, timelineMonthsQuery } from "./timeline";

const { get, post } = vi.hoisted(() => ({ get: vi.fn(), post: vi.fn() }));
vi.mock("../api/client", async (original) => ({
    ...(await original<typeof import("../api/client")>()),
    api: { GET: get, POST: post },
}));

const ok = (data: unknown) => ({ data, response: new Response(null, { status: 200 }) });
const page = (items: unknown[], extra: Record<string, unknown> = {}) =>
    ok({
        items,
        page: { kind: "offset", offset: 0, totalCount: items.length, snapshot: "s" },
        warnings: { cutOffLocations: [], walkedLocations: [], missingLocations: [] },
        ...extra,
    });
const file = { path: "/photos/a.png", name: "a.png", kind: "file", metadata: { size: 1, readonly: false } };

afterEach(() => {
    get.mockReset();
    post.mockReset();
});

it("lists one folder as one location, naming every kind when it reads descendants", async () => {
    post.mockResolvedValue(page([{ libraryId: "lib", entry: file }]));
    const listing = await fetchFolderPage("lib", "/photos", 200, { recursive: true, query: " a ", foldersFirst: true });
    expect(post).toHaveBeenCalledWith("/entries", expect.anything());
    expect(post.mock.calls[0]?.[1].body).toEqual({
        scope: { locations: [{ libraryId: "lib", path: "/photos" }], recursive: true },
        filter: { query: "a", kinds: ["folder", "archive", "image", "video", "other"] },
        options: { foldersFirst: true, includeHidden: false },
        page: { kind: "offset", offset: 200, limit: 200 },
    });
    expect(listing).toMatchObject({ entries: [file], totalCount: 1, snapshot: "s", truncated: false });
});

it("locates an Entry from the Library root and treats a missing location as a missing folder", async () => {
    post.mockResolvedValue(
        page([], {
            warnings: {
                cutOffLocations: [],
                walkedLocations: [],
                missingLocations: [{ libraryId: "lib", path: "/x" }],
            },
        }),
    );
    await expect(fetchFolderPage("lib", "/x", { locate: "sub/a.png" }, { foldersOnly: true })).rejects.toMatchObject({
        status: 404,
    });
    expect(post.mock.calls[0]?.[1].body).toMatchObject({
        filter: { kinds: ["folder", "archive"] },
        page: { kind: "offset", locate: { libraryId: "lib", path: "/x/sub/a.png" } },
    });
});

it("lists a search in folder view from the folder with the bar's Scope choices and Filter, and keeps the Library-relative paths", async () => {
    post.mockResolvedValue(page([{ libraryId: "lib", entry: file }]));
    const listing = await fetchFolderSearchPage(
        "lib",
        "/photos",
        {
            recursive: false,
            insideArchives: true,
            filter: { query: "cat", rating: "none", tags: ["t"], kinds: ["image"] },
        },
        400,
        { sort: "size", order: "desc" },
        new AbortController().signal,
    );
    expect(post.mock.calls[0]?.[1].body).toEqual({
        scope: { locations: [{ libraryId: "lib", path: "/photos" }], recursive: false, insideArchives: true },
        filter: { query: "cat", rating: "none", tags: ["t"], kinds: ["image"] },
        options: { foldersFirst: true },
        sort: "size",
        order: "desc",
        page: { kind: "offset", offset: 400, limit: 200 },
    });
    // The Entry's path stays `/photos/a.png`, not the key of a Shelf.
    expect(listing).toMatchObject({ entries: [file], indexed: true });
});

it("locates an Entry of a search in folder view below the folder, and a missing folder is a missing location", async () => {
    post.mockResolvedValue(
        page([], {
            warnings: {
                cutOffLocations: [],
                walkedLocations: [],
                missingLocations: [{ libraryId: "lib", path: "/x" }],
            },
        }),
    );
    await expect(
        fetchFolderSearchPage(
            "lib",
            "/x",
            { recursive: true, insideArchives: false, filter: { query: "a" } },
            { locate: "sub/a.png" },
            { sort: "name", order: "asc" },
            new AbortController().signal,
        ),
    ).rejects.toMatchObject({ status: 404 });
    expect(post.mock.calls[0]?.[1].body.page).toMatchObject({
        kind: "offset",
        locate: { libraryId: "lib", path: "/x/sub/a.png" },
    });
});

it("sends a Shelf's Scope and Filter as they are, and holds its walked, cut-off, and missing locations", async () => {
    post.mockResolvedValue(
        page([{ libraryId: "b", entry: file }], {
            warnings: {
                cutOffLocations: [{ libraryId: "a", path: "/" }],
                walkedLocations: [{ libraryId: "b", path: "/" }],
                missingLocations: [{ libraryId: "b", path: "/gone" }],
            },
        }),
    );
    const scope = {
        locations: [
            { libraryId: "a", path: "/" },
            { libraryId: "b", path: "/gone" },
        ],
        recursive: true,
        insideArchives: true,
    };
    const listing = await fetchShelfPage(
        scope,
        { query: "x", rating: "good", tags: ["t"] },
        { locate: "/photos/a.png", locateLibraryId: "b" },
        { sort: "name", order: "asc" },
        new AbortController().signal,
    );
    expect(post.mock.calls[0]?.[1].body).toEqual({
        scope,
        filter: { query: "x", rating: "good", tags: ["t"] },
        options: { foldersFirst: true },
        sort: "name",
        order: "asc",
        page: { kind: "offset", locate: { libraryId: "b", path: "/photos/a.png" }, limit: 200 },
    });
    expect(listing.entries[0]?.path).toBe("/b/photos/a.png");
    expect(listing.truncated).toBe(true);
    expect(listing.indexed).toBe(false);
    expect(listing.missingLocations).toEqual([{ libraryId: "b", path: "/gone" }]);
});

it("sends a Shelf's Filter without kinds when it names none", async () => {
    post.mockResolvedValue(page([]));
    await fetchShelfPage(
        { locations: [{ libraryId: "a", path: "/" }], recursive: true },
        {},
        0,
        { sort: "name", order: "asc" },
        new AbortController().signal,
    );
    expect(post.mock.calls[0]?.[1].body.filter).toEqual({});
});

it("reads the summary of direct children as summaries of one location", async () => {
    get.mockResolvedValue(
        ok({ summaryListing: true, entryDetails: true, childProbes: false, performanceLogging: false }),
    );
    post.mockResolvedValue(
        ok({
            summaries: [{ libraryId: "lib", summary: { path: "/z.zip", name: "z.zip", kind: "file", archive: true } }],
            page: { kind: "offset", offset: 0, totalCount: 1, snapshot: "s" },
            warnings: { cutOffLocations: [], walkedLocations: [], missingLocations: [] },
        }),
    );
    const listing = await fetchListingPage(
        new QueryClient(),
        "lib",
        "/",
        0,
        { sort: "kind", order: "desc" },
        new AbortController().signal,
    );
    expect(post.mock.calls[0]?.[1].body).toEqual({
        scope: { locations: [{ libraryId: "lib", path: "/" }] },
        filter: {},
        options: { fields: "summary", foldersFirst: false, includeHidden: false },
        sort: "kind",
        order: "desc",
        page: { kind: "offset", offset: 0, limit: 200 },
    });
    expect(listing).toMatchObject({ summary: true, entries: [{ path: "/z.zip", file: { archive: true } }] });
});

it("reads the metadata of several paths as places of their Library", async () => {
    post.mockResolvedValue(ok({ items: [{ libraryId: "lib", path: "/a", error: "NotFound" }] }));
    const results = await fetchEntryDetails("lib", ["/a"], new AbortController().signal);
    expect(post).toHaveBeenCalledWith(
        "/entries/metadata",
        expect.objectContaining({ body: { places: [{ libraryId: "lib", path: "/a" }] } }),
    );
    expect(results).toEqual([{ libraryId: "lib", path: "/a", error: "NotFound" }]);
});

it("counts the months of the timeline over the roots of its Libraries with the insides of archives", async () => {
    post.mockResolvedValue(ok({ months: [{ month: "2026-01", count: 2 }] }));
    const months = await new QueryClient().fetchQuery(timelineMonthsQuery(librariesTimeline(["a", "b"])));
    expect(post.mock.calls[0]?.[0]).toBe("/entries/months");
    expect(post.mock.calls[0]?.[1].body).toEqual({
        scope: {
            locations: [
                { libraryId: "a", path: "/" },
                { libraryId: "b", path: "/" },
            ],
            recursive: true,
            insideArchives: true,
        },
        filter: { kinds: ["image", "video"] },
    });
    expect(months).toEqual([{ month: "2026-01", count: 2 }]);
});

it("reads a Shelf's timeline and its months with its Scope and Filter as they are", async () => {
    const source = {
        scope: {
            locations: [
                { libraryId: "a", path: "/trips" },
                { libraryId: "b", path: "/" },
                { libraryId: "a", path: "/x" },
            ],
            recursive: true,
        },
        filter: { query: "sea", kinds: ["image" as const] },
    };
    expect(locationLibraries(source)).toEqual(["a", "b"]);
    post.mockResolvedValue(
        ok({
            items: [],
            page: { kind: "cursor" },
            warnings: { cutOffLocations: [], walkedLocations: [], missingLocations: [] },
        }),
    );
    await new TimelineStore(source, { kind: "month", month: "2026-01" }).ensureInitial();
    expect(post.mock.calls[0]?.[1].body).toEqual({
        scope: source.scope,
        filter: source.filter,
        sort: "timeline_date",
        page: { kind: "cursor", month: "2026-01", limit: 200 },
    });
    post.mockResolvedValue(ok({ months: [] }));
    const client = new QueryClient();
    await client.fetchQuery(timelineMonthsQuery(source));
    expect(post.mock.calls[1]?.[1].body).toEqual({ scope: source.scope, filter: source.filter });
    // A change to one of the Libraries of the locations rereads the months.
    const invalidate = vi.spyOn(client, "invalidateQueries");
    await refreshTimeline(client, ["b"]);
    const predicate = invalidate.mock.calls[0]?.[0]?.predicate;
    expect(predicate?.(client.getQueryCache().find({ queryKey: timelineMonthsQuery(source).queryKey })!)).toBe(true);
});
