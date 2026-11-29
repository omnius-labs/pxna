// @vitest-environment jsdom
import { QueryClientProvider } from "@tanstack/react-query";
import { RouterProvider } from "@tanstack/react-router";
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";

import type { Entry } from "../library/entries";
import { type FolderSetting, folderSettingsQuery } from "../library/folderSettings";
import { preferencesQuery, type SortPreference } from "../library/preferences";
import { librariesQuery } from "../library/queries";
import { rememberUnsavedShelf } from "../library/searchReturn";
import type { Selection } from "../library/selection";
import type { BrowseLocation } from "../location";
import { testEntry } from "../testing/entries";
import { seedFolderSettings, stubMatchMedia } from "../testing/preferences";
import { loadRouterAt } from "../testing/router";

const seen = vi.hoisted(() => ({
    gridSort: undefined as unknown,
    viewerSort: undefined as unknown,
    list: undefined as { sort: SortPreference; sortSetBy?: string; onSort: (sort: SortPreference) => void } | undefined,
}));
const { put, post } = vi.hoisted(() => ({ put: vi.fn(), post: vi.fn() }));
vi.mock("../api/client", async (original) => {
    const actual = await original<typeof import("../api/client")>();
    return { ...actual, api: { ...actual.api, PUT: put, POST: post } };
});
vi.mock("../components/AppShell", () => ({
    AppShell: ({ children, footer }: { children: ReactNode; footer: ReactNode }) => (
        <>
            {children}
            {footer}
        </>
    ),
}));
vi.mock("../components/StatusBar", () => ({
    StatusBar: ({ selectedCount }: { selectedCount: number }) => <footer>{selectedCount}</footer>,
}));
vi.mock("../components/Grid", () => ({
    Grid: ({
        onOpen,
        selection,
        onSelectionChange,
        sort,
    }: {
        onOpen: (entry: Entry) => void;
        selection: Selection;
        onSelectionChange: (selection: Selection) => void;
        sort: unknown;
    }) => {
        seen.gridSort = sort;
        return (
            <button
                type="button"
                data-grid
                data-anchor={selection.anchor}
                onClick={() =>
                    onSelectionChange({
                        items: new Map([
                            [
                                "/videos/clip.mp4",
                                { size: 1, folder: false, readonly: false, entry: testEntry("/videos/clip.mp4") },
                            ],
                        ]),
                        anchor: 42,
                    })
                }
                onAuxClick={() => onOpen({ ...testEntry("/videos/book.zip"), file: { archive: true } })}
                onDoubleClick={() =>
                    onOpen({
                        name: "clip.mp4",
                        path: "/videos/clip.mp4",
                        kind: "file",
                        metadata: { size: 1, readonly: false, contentType: "video/mp4" },
                        file: { archive: false },
                    })
                }
            >
                clip.mp4
            </button>
        );
    },
}));
vi.mock("../components/List", () => ({
    List: (props: NonNullable<typeof seen.list>) => {
        seen.list = props;
        return <span data-list />;
    },
}));
vi.mock("../components/Viewer", () => ({
    Viewer: ({
        location,
        onChange,
        sort,
    }: {
        location: BrowseLocation;
        onChange: (view: string | undefined) => void;
        sort: unknown;
    }) => {
        seen.viewerSort = sort;
        return (
            <>
                <span data-viewer>{location.view}</span>
                <button type="button" data-next onClick={() => onChange("sub/clip.mp4")}>
                    次
                </button>
                <button type="button" data-close onClick={() => onChange(undefined)}>
                    閉じる
                </button>
            </>
        );
    },
}));

async function harness(href = "/browse/photos/videos", loaded = true, folders: FolderSetting[] = []) {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    const restore = stubMatchMedia(false);
    const router = await loadRouterAt(href);
    const client = router.options.context.queryClient;
    seedFolderSettings(client, folders);
    if (loaded) client.setQueryData(librariesQuery.queryKey, [{ id: "photos", name: "Photos", readonly: false }]);
    await act(async () =>
        root.render(
            <QueryClientProvider client={client}>
                <RouterProvider router={router} />
            </QueryClientProvider>,
        ),
    );
    return {
        host,
        router,
        client,
        dispose: async () => {
            await act(async () => root.unmount());
            host.remove();
            router.history.destroy();
            client.clear();
            restore();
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
it("opens a video tile through BrowsePage into the viewer URL", async () => {
    const h = await harness();
    try {
        await act(async () =>
            h.host.querySelector("button")!.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })),
        );
        await wait(() => expect(h.router.state.location.search).toEqual({ view: "clip.mp4" }));
        expect(h.host.querySelector("[data-viewer]")?.textContent).toBe("clip.mp4");
    } finally {
        await h.dispose();
    }
});
it("switches the listing and clears selection when the view changes", async () => {
    const h = await harness();
    try {
        await act(async () => h.host.querySelector<HTMLButtonElement>("[data-grid]")!.click());
        expect(h.host.querySelector("footer")?.textContent).toBe("1");
        await act(async () => {
            h.client.setQueryData(preferencesQuery.queryKey, (current) => ({
                ...current!,
                wide: { ...current!.wide, view: "list" as const },
            }));
        });
        await wait(() => expect(h.host.querySelector("[data-list]")).not.toBeNull());
        expect(h.host.querySelector("[data-grid]")).toBeNull();
        expect(h.host.querySelector("footer")?.textContent).toBe("0");
    } finally {
        await h.dispose();
    }
});
it("preserves selected paths and clears only the anchor on sorting", async () => {
    const h = await harness();
    try {
        await act(async () => h.host.querySelector<HTMLButtonElement>("[data-grid]")!.click());
        expect(h.host.querySelector("[data-grid]")?.getAttribute("data-anchor")).toBe("42");
        await act(async () => {
            h.client.setQueryData(preferencesQuery.queryKey, (current) => ({
                ...current!,
                sort: { key: "size" as const, order: "desc" as const },
            }));
        });
        await wait(() => expect(h.host.querySelector("[data-grid]")?.getAttribute("data-anchor")).toBeNull());
        expect(h.host.querySelector("footer")?.textContent).toBe("1");
    } finally {
        await h.dispose();
    }
});

it("フォルダ表示で / を押すと、最初は条件のない Unsaved Shelf を、使った後は最後の Unsaved Shelf を開く", async () => {
    const h = await harness("/browse/photos/videos");
    try {
        await act(async () => {
            window.dispatchEvent(new KeyboardEvent("keydown", { key: "/", bubbles: true }));
        });
        await wait(() => expect(h.router.state.location.href).toBe("/search"));
        rememberUnsavedShelf({ starts: [{ libraryId: "photos", path: "/videos" }], query: "cat", tags: [] });
        await act(async () => h.router.navigate({ href: "/browse/photos/videos" }));
        await act(async () => {
            window.dispatchEvent(new KeyboardEvent("keydown", { key: "/", bubbles: true }));
        });
        await wait(() => expect(h.router.state.location.href).toBe("/search?start=photos%2Fvideos&q=cat"));
    } finally {
        await h.dispose();
    }
});

it("Library の取得前は選択を始めず、取得後に一覧を出す", async () => {
    const h = await harness("/browse/photos/videos", false);
    try {
        expect(h.host.querySelector("[data-grid]")).toBeNull();
        await act(async () => {
            h.client.setQueryData(librariesQuery.queryKey, [{ id: "photos", name: "Photos", readonly: false }]);
        });
        await wait(() => expect(h.host.querySelector("[data-grid]")).not.toBeNull());
    } finally {
        await h.dispose();
    }
});

const videosList: FolderSetting = {
    libraryId: "photos",
    path: "/videos",
    display: { wide: { view: "list" }, sort: { key: "size", order: "desc" } },
};

it("takes folder view's Layout and sort from the folder settings, and a subfolder takes them too", async () => {
    const h = await harness("/browse/photos/videos", true, [videosList]);
    try {
        expect(h.host.querySelector("[data-list]")).not.toBeNull();
        expect(seen.list?.sort).toEqual({ key: "size", order: "desc" });
        // The folder has its own settings, so the switch starts on and the headers can sort.
        expect(seen.list?.sortSetBy).toBeUndefined();
        await act(async () => h.router.navigate({ href: "/browse/photos/videos/sub?view=a.mp4" }));
        await wait(() => expect(seen.viewerSort).toEqual({ key: "size", order: "desc" }));
        expect(seen.list?.sort).toEqual({ key: "size", order: "desc" });
        expect(h.client.getQueryData(preferencesQuery.queryKey)?.wide.view).toBe("grid");
    } finally {
        await h.dispose();
    }
});

it("saves a header sort for the folder while the switch is on, and leaves a folder's sort alone while it is off", async () => {
    put.mockImplementation(async (_path, { params, body }) => ({
        data: { libraryId: params.path.libraryId, path: params.query.path, display: body.display },
        response: new Response(null, { status: 200 }),
    }));
    const h = await harness("/browse/photos/videos", true, [videosList]);
    try {
        await act(async () => seen.list?.onSort({ key: "name", order: "asc" }));
        const videos = () =>
            h.client.getQueryData(folderSettingsQuery.queryKey)?.settings.find((item) => item.path === "/videos");
        expect(videos()?.display).toEqual({ wide: { view: "list" }, sort: { key: "name", order: "asc" } });
        await wait(() => expect(put).toHaveBeenCalledTimes(1));
        await act(async () => h.router.navigate({ href: "/browse/photos/videos/sub" }));
        // The subfolder has no settings of its own, so the switch is off there and the sort of /videos cannot be changed from it.
        await wait(() => expect(seen.list?.sortSetBy).toBe("Photos/videos"));
        await act(async () => seen.list?.onSort({ key: "size", order: "asc" }));
        expect(videos()?.display.sort).toEqual({ key: "name", order: "asc" });
        expect(h.client.getQueryData(preferencesQuery.queryKey)?.sort).toEqual({ key: "name", order: "asc" });
        expect(h.client.getQueryData(folderSettingsQuery.queryKey)?.settings).toHaveLength(1);
    } finally {
        await h.dispose();
    }
});

/// The answer of `POST /entries` that lists `paths`.
const entryPage = (paths: string[]) => ({
    data: {
        items: paths.map((path) => ({ libraryId: "photos", entry: testEntry(path) })),
        page: { totalCount: paths.length, offset: 0, snapshot: "s" },
        warnings: { missingStarts: [], cutOffStarts: [] },
    },
    response: new Response(null, { status: 200 }),
});
const openArchive = (h: Awaited<ReturnType<typeof harness>>) =>
    act(async () => h.host.querySelector("[data-grid]")!.dispatchEvent(new MouseEvent("auxclick", { bubbles: true })));

it("opens an archive as a folder by default", async () => {
    post.mockReset();
    const h = await harness();
    try {
        await openArchive(h);
        await wait(() => expect(h.router.state.location.href).toBe("/browse/photos/videos/book.zip"));
        expect(post).not.toHaveBeenCalled();
    } finally {
        await h.dispose();
    }
});

it("opens an archive in the viewer at its first image in its own sort when its folder says so, and back returns", async () => {
    post.mockReset().mockResolvedValue(entryPage(["/videos/book.zip/002.png"]));
    const h = await harness("/browse/photos/videos", true, [
        { libraryId: "photos", path: "/videos", display: { archiveOpen: "viewer" } },
        { libraryId: "photos", path: "/videos/book.zip", display: { sort: { key: "name", order: "desc" } } },
    ]);
    try {
        await openArchive(h);
        await wait(() => expect(h.router.state.location.href).toBe("/browse/photos/videos/book.zip?view=002.png"));
        expect(post).toHaveBeenCalledWith("/entries", {
            body: {
                scope: { starts: [{ libraryId: "photos", path: "/videos/book.zip" }], recursive: false },
                filter: { kinds: ["image", "video"] },
                options: { foldersFirst: true },
                sort: "name",
                order: "desc",
                page: { kind: "offset", offset: 0, limit: 1 },
            },
            signal: undefined,
        });
        h.router.history.back();
        await wait(() => expect(h.router.state.location.href).toBe("/browse/photos/videos"));
    } finally {
        await h.dispose();
    }
});

it.each([
    ["has no image or video", () => post.mockResolvedValue(entryPage([]))],
    ["cannot be read", () => post.mockRejectedValue(new Error("down"))],
])("shows the archive's listing without the viewer when it %s", async (_name, answer) => {
    post.mockReset();
    answer();
    const h = await harness("/browse/photos/videos", true, [
        { libraryId: "photos", path: "/", display: { archiveOpen: "viewer" } },
    ]);
    try {
        await openArchive(h);
        await wait(() => expect(h.router.state.location.href).toBe("/browse/photos/videos/book.zip"));
        expect(post).toHaveBeenCalledTimes(1);
    } finally {
        await h.dispose();
    }
});
