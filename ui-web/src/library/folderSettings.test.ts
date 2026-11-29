import { QueryClient } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import {
    type FolderSetting,
    type FolderSettings,
    FolderSettingsWriter,
    folderChain,
    folderSettingsQuery,
    patchFolderDisplay,
    resolveArchiveOpen,
    resolveFolderValues,
    UNREAD_FOLDER_SETTINGS,
} from "./folderSettings";
import { refreshLibrary } from "./listing";
import { DEFAULT_PREFERENCES, type Preferences } from "./preferences";

const { api } = vi.hoisted(() => ({ api: { GET: vi.fn(), POST: vi.fn() } }));
vi.mock("../api/client", async (original) => ({
    ...(await original<typeof import("../api/client")>()),
    api,
}));

const preferences: Preferences = {
    ...DEFAULT_PREFERENCES,
    wide: { ...DEFAULT_PREFERENCES.wide, view: "grid", tileSize: 3 },
    narrow: { ...DEFAULT_PREFERENCES.narrow, view: "list", tileSize: 2 },
    sort: { key: "name", order: "asc" },
};
const read = (settings: FolderSetting[]): FolderSettings => ({ settings, unread: false });

describe("resolving", () => {
    const settings = read([
        {
            libraryId: "p",
            path: "/books",
            display: { wide: { view: "list" }, sort: { key: "modified_at", order: "desc" } },
        },
        { libraryId: "p", path: "/books/comics", display: { wide: { tileSize: 5 }, archiveOpen: "viewer" } },
        { libraryId: "q", path: "/books/comics", display: { wide: { view: "grid" } } },
        { libraryId: "p", path: "/books/comics/a.zip/inner", display: { wide: { thumbnailShape: "fit" } } },
    ]);

    it("lists a folder and the folders above it, nearest first, through archives by their joined path", () => {
        expect(folderChain("/")).toEqual(["/"]);
        expect(folderChain("/a/b.zip/c")).toEqual(["/a/b.zip/c", "/a/b.zip", "/a", "/"]);
    });

    it("takes each value from the folder, then the nearest folder above that sets it, then the display preferences", () => {
        expect(resolveFolderValues(settings, preferences, "p", "/books/comics/a.zip/inner", false)).toEqual({
            values: {
                view: "list",
                tileSize: 5,
                thumbnailShape: "fit",
                sort: { key: "modified_at", order: "desc" },
                archiveOpen: "viewer",
            },
            sources: {
                view: "/books",
                tileSize: "/books/comics",
                thumbnailShape: "/books/comics/a.zip/inner",
                sort: "/books",
                archiveOpen: "/books/comics",
            },
        });
        expect(resolveFolderValues(settings, preferences, "p", "/other", false)).toEqual({
            values: {
                view: "grid",
                tileSize: 3,
                thumbnailShape: "crop",
                sort: { key: "name", order: "asc" },
                archiveOpen: "folder",
            },
            sources: {
                view: undefined,
                tileSize: undefined,
                thumbnailShape: undefined,
                sort: undefined,
                archiveOpen: undefined,
            },
        });
    });

    it("reads the per-set values from the set of the screen width", () => {
        const narrow = resolveFolderValues(settings, preferences, "p", "/books/comics", true);
        expect(narrow.values).toMatchObject({ view: "list", tileSize: 2, sort: { key: "modified_at", order: "desc" } });
        expect(narrow.sources).toMatchObject({ view: undefined, tileSize: undefined, sort: "/books" });
    });

    it("lets an open Shelf decide how an archive opens before the folders", () => {
        expect(resolveArchiveOpen(settings, preferences, "p", "/books/comics/a.zip")).toBe("viewer");
        expect(resolveArchiveOpen(settings, preferences, "p", "/books/comics/a.zip", "folder")).toBe("folder");
        expect(resolveArchiveOpen(settings, { ...preferences, archiveOpen: "viewer" }, "q", "/x.zip")).toBe("viewer");
    });

    it("adds a change to a folder's settings in the set in use, leaving its other values", () => {
        const display = { narrow: { view: "list" as const }, archiveOpen: "viewer" as const };
        expect(patchFolderDisplay(display, { tileSize: 4 }, false, preferences.sort)).toEqual({
            narrow: { view: "list" },
            wide: { tileSize: 4 },
            archiveOpen: "viewer",
        });
        expect(patchFolderDisplay(display, { sort: { order: "desc" } }, true, preferences.sort)).toEqual({
            ...display,
            sort: { key: "name", order: "desc" },
        });
    });
});

describe("writing", () => {
    let client: QueryClient;
    const put = vi.fn();
    const remove = vi.fn();
    const notify = vi.fn();
    const writer = () => new FolderSettingsWriter(client, { delayMs: 500, put, remove, notify });
    const cached = () => client.getQueryData(folderSettingsQuery.queryKey);
    const saved: FolderSetting = { libraryId: "p", path: "/a", display: { wide: { view: "list" } } };

    beforeEach(() => {
        vi.useFakeTimers();
        client = new QueryClient();
        client.setQueryData(folderSettingsQuery.queryKey, read([saved]));
        put.mockReset().mockImplementation(async (libraryId, path, display) => ({ libraryId, path, display }));
        remove.mockReset().mockResolvedValue(undefined);
        notify.mockReset();
    });
    afterEach(() => vi.useRealTimers());

    it("sends one PUT with the whole of a folder's settings after a burst of changes", async () => {
        const w = writer();
        w.update("p", "/a", (display) => ({ ...display, archiveOpen: "viewer" }));
        w.update("p", "/a", (display) => ({ ...display, wide: { ...display.wide, tileSize: 4 } }));
        w.update("p", "/b", () => ({ sort: { key: "size", order: "asc" } }));
        expect(cached()?.settings).toHaveLength(2);
        await vi.advanceTimersByTimeAsync(500);
        expect(put).toHaveBeenCalledTimes(2);
        expect(put).toHaveBeenCalledWith("p", "/a", { wide: { view: "list", tileSize: 4 }, archiveOpen: "viewer" });
        expect(put).toHaveBeenCalledWith("p", "/b", { sort: { key: "size", order: "asc" } });
    });

    it("returns a folder to its saved settings and notifies when the PUT fails", async () => {
        put.mockRejectedValue(new Error("down"));
        const w = writer();
        w.update("p", "/a", (display) => ({ ...display, archiveOpen: "viewer" }));
        w.update("p", "/new", () => ({ archiveOpen: "viewer" }));
        await vi.advanceTimersByTimeAsync(500);
        expect(cached()).toEqual(read([saved]));
        expect(notify).toHaveBeenCalledWith("Could not save the settings of the folder.");
    });

    it("removes a folder's settings, and keeps them and notifies when the DELETE fails", async () => {
        const w = writer();
        remove.mockRejectedValueOnce(new Error("down"));
        expect(await w.remove("p", "/a")).toBe(false);
        expect(cached()).toEqual(read([saved]));
        expect(notify).toHaveBeenCalledWith("Could not reset the settings of the folder.");
        w.update("p", "/a", (display) => ({ ...display, archiveOpen: "viewer" }));
        expect(await w.remove("p", "/a")).toBe(true);
        await vi.advanceTimersByTimeAsync(500);
        expect(put).not.toHaveBeenCalled();
        expect(cached()).toEqual(read([]));
    });

    it("waits for a write being sent before removing, and keeps the removed settings out of the cache", async () => {
        let finish!: () => void;
        put.mockImplementation(
            (libraryId, path, display) => new Promise((done) => (finish = () => done({ libraryId, path, display }))),
        );
        const w = writer();
        w.update("p", "/a", (display) => ({ ...display, archiveOpen: "viewer" }));
        await vi.advanceTimersByTimeAsync(500);
        expect(put).toHaveBeenCalledTimes(1);
        const removing = w.remove("p", "/a");
        await vi.advanceTimersByTimeAsync(0);
        expect(remove).not.toHaveBeenCalled();
        finish();
        expect(await removing).toBe(true);
        expect(remove).toHaveBeenCalledTimes(1);
        expect(cached()).toEqual(read([]));
    });

    it("writes nothing while the folder settings are unread", async () => {
        client.setQueryData(folderSettingsQuery.queryKey, UNREAD_FOLDER_SETTINGS);
        const w = writer();
        w.update("p", "/a", () => ({ archiveOpen: "viewer" }));
        expect(await w.remove("p", "/a")).toBe(false);
        await vi.advanceTimersByTimeAsync(500);
        expect(put).not.toHaveBeenCalled();
        expect(remove).not.toHaveBeenCalled();
        expect(cached()).toEqual(UNREAD_FOLDER_SETTINGS);
    });
});

it("reads the folder settings again when a Library changes", async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    api.GET.mockResolvedValue({ data: { settings: [] }, response: new Response(null, { status: 200 }) });
    await client.fetchQuery(folderSettingsQuery);
    expect(client.getQueryState(folderSettingsQuery.queryKey)?.isInvalidated).toBe(false);
    await refreshLibrary(client, "p");
    expect(client.getQueryState(folderSettingsQuery.queryKey)?.isInvalidated).toBe(true);
});
