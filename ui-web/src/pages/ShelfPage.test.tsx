// @vitest-environment jsdom
import { type QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { RouterProvider } from "@tanstack/react-router";
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";

import { ListingNotices } from "../components/ListingNotices";
import { type EntryActionState, useEntryActions } from "../library/actionContext";
import { requestPanelUnfold } from "../library/conditionsPanel";
import type { Entry } from "../library/entries";
import { librariesQuery } from "../library/queries";
import { tagVocabularyQuery } from "../library/ratingTags";
import type { Selection } from "../library/selection";
import { type Shelf, shelvesQuery } from "../library/shelves";
import { timelineStatusQuery } from "../library/timeline";
import { searchInFolder } from "../library/useSearchBar";
import { el } from "../testing/elements";
import { testEntry } from "../testing/entries";
import { entryPage } from "../testing/entryPages";
import { seedFolderSettings, stubMatchMedia, stubResizeObserver } from "../testing/preferences";
import { loadRouterAt } from "../testing/router";

/// The value of a lookup that the test knows succeeds.
function need<T>(value: T | null | undefined): T {
    if (value === null || value === undefined) throw new Error("expected a value");
    return value;
}

const grid = vi.hoisted(() => ({
    source: undefined as unknown,
    place: undefined as unknown,
    expectIndex: undefined as unknown,
    tileSize: undefined as unknown,
    shape: undefined as unknown,
    actions: undefined as EntryActionState | undefined,
}));
const shell = vi.hoisted(() => ({
    shelf: undefined as
        | {
              months?: { onSelectMonth: (month: string) => void };
              panel?: ReactNode;
              entering?: boolean;
              nodes?: {
                  locations: unknown;
                  excludes: unknown;
                  node: unknown;
                  onSelect: (node: { libraryId: string; path: string }) => void;
                  ignore?: (place: { libraryId: string; path: string }) => void;
              };
          }
        | undefined,
}));
vi.mock("../components/AppShell", () => ({
    forgetDrawerRequest: () => {},
    AppShell: ({
        children,
        footer,
        actions,
        shelf,
        onSearch,
    }: {
        children: ReactNode;
        footer: ReactNode;
        actions: ReactNode;
        shelf?: typeof shell.shelf;
        onSearch?: () => void;
    }) => {
        shell.shelf = shelf;
        return (
            <>
                <div data-actions>
                    {actions}
                    <button type="button" data-search onClick={onSearch}>
                        search
                    </button>
                </div>
                {shelf?.panel}
                {children}
                {footer}
            </>
        );
    },
}));
const commands = vi.hoisted(() => ({
    GET: vi.fn(),
    POST: vi.fn(),
    PUT: vi.fn(),
    transfer: {
        busy: false,
        canPaste: true,
        paste: vi.fn(),
        upload: vi.fn(),
        transfer: vi.fn(),
    },
}));
vi.mock("../library/transfer", async (original) => ({
    ...(await original<typeof import("../library/transfer")>()),
    useTransfer: () => commands.transfer,
}));
vi.mock("../api/client", async (original) => {
    const actual = await original<typeof import("../api/client")>();
    return { ...actual, api: { ...actual.api, GET: commands.GET, POST: commands.POST, PUT: commands.PUT } };
});
vi.mock("../components/StatusBar", () => ({
    StatusBar: ({ selectedCount }: { selectedCount: number }) => <footer>{selectedCount}</footer>,
}));
const select = (path: string) => ({
    items: new Map([[path, { size: 1, folder: false, readonly: false, entry: testEntry(path) }]]),
    anchor: 0,
});
vi.mock("../components/Grid", () => ({
    Grid: ({
        source,
        place,
        expectIndex,
        tileSize,
        shape,
        onOpen,
        onSelectionChange,
    }: {
        source: unknown;
        place?: (entry: Entry) => string;
        expectIndex?: boolean;
        tileSize: number;
        shape: string;
        onOpen: (entry: Entry) => void;
        onSelectionChange: (selection: Selection) => void;
    }) => {
        grid.actions = useEntryActions();
        grid.source = source;
        grid.place = place;
        grid.expectIndex = expectIndex;
        grid.tileSize = tileSize;
        grid.shape = shape;
        return (
            <>
                <button
                    type="button"
                    data-grid
                    onClick={() => onSelectionChange(select("/photos/videos/clip.mp4"))}
                    onDoubleClick={() =>
                        onOpen({
                            name: "clip.mp4",
                            path: "/photos/videos/clip.mp4",
                            kind: "file",
                            metadata: { size: 1, readonly: false, contentType: "video/mp4" },
                            file: { archive: false },
                        })
                    }
                >
                    clip.mp4
                </button>
                <button type="button" data-readonly onClick={() => onSelectionChange(select("/videos/x.mp4"))}>
                    x.mp4
                </button>
                <button
                    type="button"
                    data-folder
                    onClick={() => onOpen({ name: "sub", path: "/photos/videos/sub", kind: "folder" })}
                >
                    sub
                </button>
                <button
                    type="button"
                    data-archive
                    onClick={() =>
                        onOpen({ name: "book.zip", path: "/videos/book.zip", kind: "file", file: { archive: true } })
                    }
                >
                    book.zip
                </button>
            </>
        );
    },
}));
vi.mock("../components/List", () => ({ List: () => <span data-list /> }));
vi.mock("../components/Viewer", () => ({
    Viewer: ({
        location,
        source,
        onChange,
    }: {
        location: { view?: string };
        source: unknown;
        onChange: (view: string | undefined) => void;
    }) => (
        <>
            <span data-viewer>{location.view}</span>
            <span data-viewer-source>{JSON.stringify(source)}</span>
            <button type="button" data-next onClick={() => onChange("photos/videos/next.mp4")}>
                次
            </button>
            <button type="button" data-close onClick={() => onChange(undefined)}>
                閉じる
            </button>
        </>
    ),
    TimelineViewer: ({ source, view }: { source: unknown; view: string }) => (
        <span data-timeline-viewer>{`${view}:${JSON.stringify(source)}`}</span>
    ),
}));
const timelineGrid = vi.hoisted(() => ({
    onVisibleMonth: undefined as ((month: string | undefined) => void) | undefined,
    anchor: undefined as unknown,
}));
vi.mock("../components/TimelineGrid", () => ({
    TimelineGrid: ({
        store,
        onVisibleMonth,
    }: {
        store: { anchor: unknown };
        onVisibleMonth: (month: string | undefined) => void;
    }) => {
        grid.actions = useEntryActions();
        timelineGrid.onVisibleMonth = onVisibleMonth;
        timelineGrid.anchor = store.anchor;
        return <span data-timeline-grid />;
    },
}));

const libraries = [
    { id: "photos", name: "Photos", readonly: false },
    { id: "videos", name: "Videos", readonly: true },
];
const trips: Shelf = {
    id: "s1",
    name: "Trips",
    type: "normal",
    scope: {
        locations: [
            { libraryId: "photos", path: "/trips" },
            { libraryId: "videos", path: "/" },
        ],
        recursive: true,
        insideArchives: true,
    },
    filter: { kinds: ["image", "video"] },
    display: { wide: { view: "grid", tileSize: 5 } },
};

async function harness(
    href: string,
    prepare?: (client: QueryClient) => void,
    storage: Record<string, string> = {},
    narrow = false,
) {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    window.localStorage.clear();
    for (const [key, value] of Object.entries(storage)) window.localStorage.setItem(key, value);
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    const restore = stubMatchMedia(narrow);
    const restoreObserver = stubResizeObserver();
    const router = await loadRouterAt(href);
    const client = router.options.context.queryClient;
    client.setQueryData(librariesQuery.queryKey, libraries);
    client.setQueryData(tagVocabularyQuery.queryKey, ["a", "b"]);
    client.setQueryData(shelvesQuery.queryKey, { shelves: [trips] });
    prepare?.(client);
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
        dispose: async () => {
            await act(async () => root.unmount());
            host.remove();
            router.history.destroy();
            client.clear();
            restore();
            restoreObserver();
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
const key = (value: string) =>
    act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: value, bubbles: true }));
    });
const cancel = () =>
    act(async () =>
        [...document.querySelectorAll<HTMLButtonElement>("[role=dialog] button, [role=alertdialog] button")]
            .find((button) => button.textContent === "Cancel")!
            .click(),
    );
afterEach(() => {
    commands.GET.mockReset();
    commands.POST.mockReset();
    commands.PUT.mockReset();
    commands.transfer.paste.mockReset();
    commands.transfer.upload.mockReset();
    commands.transfer.transfer.mockReset();
    grid.source = undefined;
    grid.place = undefined;
    grid.expectIndex = undefined;
    grid.tileSize = undefined;
});

it("shows the Library name in the parent folder while a Shelf reads descendants in several Libraries, and expects the index", async () => {
    const h = await harness("/shelves/s1");
    try {
        expect(grid.expectIndex).toBe(true);
        const place = grid.place as (entry: Entry) => string;
        expect(place(testEntry("/photos/a/b/x.png"))).toBe("Photos/a/b");
        expect(place(testEntry("/videos/x.mp4"))).toBe("Videos");
    } finally {
        await h.dispose();
    }
});

it("shows the parent folder relative to the location when there is one location, as in a node", async () => {
    const h = await harness("/shelves/s1?node=photos%2Fa");
    try {
        const place = grid.place as (entry: Entry) => string;
        expect(place(testEntry("/photos/a/x.png"))).toBe(".");
        expect(place(testEntry("/photos/a/b/x.png"))).toBe("b");
    } finally {
        await h.dispose();
    }
});

it("shows the parent folder of a flat Shelf with locations in several Libraries", async () => {
    const h = await harness("/shelves/s2", (client) =>
        client.setQueryData(shelvesQuery.queryKey, {
            shelves: [{ ...trips, id: "s2", scope: { ...trips.scope, recursive: false } } satisfies Shelf],
        }),
    );
    try {
        expect(grid.expectIndex).toBe(false);
        const place = grid.place as (entry: Entry) => string;
        expect(place(testEntry("/photos/trips/x.png"))).toBe("Photos/trips");
    } finally {
        await h.dispose();
    }
});

it("lists a saved Shelf with its Scope and Filter as the daemon returned them, and its own display values", async () => {
    const h = await harness("/shelves/s1");
    try {
        expect(grid.source).toEqual({ kind: "shelf", scope: trips.scope, filter: trips.filter });
        expect(h.host.querySelector("[data-grid]")).not.toBeNull();
        expect(grid.tileSize).toBe(5);
        expect(h.host.querySelector("section[aria-label=Conditions]")?.textContent).toContain("Photos/trips");
    } finally {
        await h.dispose();
    }
});

it("shows a saved Shelf in the list when its Layout is the list", async () => {
    const h = await harness("/shelves/s2", (client) =>
        client.setQueryData(shelvesQuery.queryKey, {
            shelves: [{ ...trips, id: "s2", display: { wide: { view: "list" } } } satisfies Shelf],
        }),
    );
    try {
        expect(h.host.querySelector("[data-list]")).not.toBeNull();
    } finally {
        await h.dispose();
    }
});

it("shows Not found for a Shelf the daemon does not return", async () => {
    const h = await harness("/shelves/gone");
    try {
        expect(h.host.textContent).toContain("This Shelf was not found.");
        expect(grid.source).toBeUndefined();
    } finally {
        await h.dispose();
    }
});

it("applies a changed condition of a saved Shelf to the listing at once", async () => {
    const h = await harness("/shelves/s1");
    try {
        const bar = () => el(h.host, "section[aria-label=Conditions]");
        await act(async () => bar().querySelector<HTMLButtonElement>("#shelf-panel-flat")!.click());
        expect(grid.source).toMatchObject({ scope: { locations: trips.scope.locations, recursive: false } });
        expect(h.router.state.location.href).toBe("/shelves/s1");
    } finally {
        await h.dispose();
    }
});

it("opens the viewer, moves, and closes it while keeping the search", async () => {
    const h = await harness("/shelves/s1?q=clip");
    try {
        await act(async () => el(h.host, "[data-grid]").dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
        await wait(() =>
            expect(h.router.state.location.href).toBe("/shelves/s1?view=photos%2Fvideos%2Fclip.mp4&q=clip"),
        );
        expect(h.host.querySelector("[data-viewer]")?.textContent).toBe("photos/videos/clip.mp4");
        expect(h.host.querySelector("[data-viewer-source]")?.textContent).toContain('"query":"clip"');
        await act(async () => el<HTMLButtonElement>(h.host, "[data-next]").click());
        await wait(() =>
            expect(h.router.state.location.href).toBe("/shelves/s1?view=photos%2Fvideos%2Fnext.mp4&q=clip"),
        );
        await act(async () => el<HTMLButtonElement>(h.host, "[data-close]").click());
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/s1?q=clip"));
    } finally {
        await h.dispose();
    }
});

it("opens the viewer of a saved Shelf at its URL", async () => {
    const h = await harness("/shelves/s1");
    try {
        await act(async () => el(h.host, "[data-grid]").dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/s1?view=photos%2Fvideos%2Fclip.mp4"));
    } finally {
        await h.dispose();
    }
});

it("opens an archive of a Shelf by the Shelf's setting before its folder's, in the viewer at its first image", async () => {
    commands.POST.mockReset().mockImplementation(async (path: string) =>
        path === "/entries"
            ? entryPage("videos", [testEntry("/book.zip/001.png")])
            : { data: undefined, response: new Response(null, { status: 500 }) },
    );
    const books: Shelf = { ...trips, id: "b", display: { archiveOpen: "viewer" } };
    const h = await harness("/shelves/b", (client) => {
        client.setQueryData(shelvesQuery.queryKey, { shelves: [books, { ...trips, id: "c" }] });
        seedFolderSettings(client, [{ libraryId: "videos", path: "/", display: { archiveOpen: "folder" } }]);
    });
    try {
        await act(async () => el<HTMLButtonElement>(h.host, "[data-archive]").click());
        await wait(() => expect(h.router.state.location.href).toBe("/browse/videos/book.zip?view=001.png"));
        expect(commands.POST).toHaveBeenCalledWith(
            "/entries",
            expect.objectContaining({
                body: expect.objectContaining({
                    scope: { locations: [{ libraryId: "videos", path: "/book.zip" }], recursive: false },
                    filter: { kinds: ["image", "video"] },
                }),
            }),
        );
        // A Shelf that does not set it takes the folder's setting, here to open as a folder.
        // A normal Shelf's archive that opens as a folder moves to it as a node.
        await act(async () => h.router.navigate({ href: "/shelves/c" }));
        await act(async () => el<HTMLButtonElement>(h.host, "[data-archive]").click());
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/c?node=videos%2Fbook.zip"));
        expect(commands.POST).toHaveBeenCalledTimes(1);
    } finally {
        await h.dispose();
    }
});

it("drops the selection when a condition of the search changes and keeps it when only the viewer changes", async () => {
    const h = await harness("/shelves/s1?q=clip");
    const choose = async () => {
        await act(async () => el<HTMLButtonElement>(h.host, "[data-grid]").click());
        expect(h.host.querySelector("footer")?.textContent).toBe("1");
    };
    const go = async (href: string) => {
        await act(async () => h.router.navigate({ href }));
        await wait(() => expect(h.router.state.location.href).toBe(href));
    };
    try {
        await choose();
        await go("/shelves/s1?q=clip&tag=a");
        expect(h.host.querySelector("footer")?.textContent).toBe("0");
        await choose();
        await go("/shelves/s1?view=photos%2Fvideos%2Fclip.mp4&q=clip&tag=a");
        expect(h.host.querySelector("footer")?.textContent).toBe("1");
        await go("/shelves/s1?q=clip&tag=a&kind=image");
        expect(h.host.querySelector("footer")?.textContent).toBe("0");
    } finally {
        await h.dispose();
    }
});

it("renames and deletes an Entry of a writable Library, and offers neither in a read-only Library", async () => {
    const h = await harness("/shelves/s1?q=clip");
    try {
        await act(async () => el<HTMLButtonElement>(h.host, "[data-grid]").click());
        await key("F2");
        await wait(() => expect(document.querySelector('input[aria-label="Name"]')).not.toBeNull());
        await cancel();
        await wait(() => expect(document.querySelector('input[aria-label="Name"]')).toBeNull());
        await key("Delete");
        await wait(() => expect(document.querySelector('[role="alertdialog"]')).not.toBeNull());
        await cancel();
        await wait(() => expect(document.querySelector('[role="alertdialog"]')).toBeNull());
        await act(async () => el<HTMLButtonElement>(h.host, "[data-readonly]").click());
        await key("F2");
        await key("Delete");
        expect(document.querySelector('input[aria-label="Name"]')).toBeNull();
        expect(document.querySelector('[role="alertdialog"]')).toBeNull();
    } finally {
        await h.dispose();
    }
});

it("lists the missing locations with their Library names above the results", async () => {
    const h = await harness("/shelves/s1");
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    try {
        await act(async () =>
            root.render(
                <QueryClientProvider client={h.router.options.context.queryClient}>
                    <ListingNotices
                        truncated={true}
                        indexing={true}
                        missing={[
                            { libraryId: "photos", path: "/gone" },
                            { libraryId: "lost", path: "/" },
                        ]}
                    />
                </QueryClientProvider>,
            ),
        );
        expect(host.textContent).toContain("The index is being built");
        expect(host.textContent).toContain("Move the locations deeper");
        expect(host.textContent).toContain("These locations no longer exist:");
        expect([...host.querySelectorAll("li")].map((item) => item.textContent)).toEqual(["Photos/gone", "lost"]);
    } finally {
        await act(async () => root.unmount());
        host.remove();
        await h.dispose();
    }
});

const ok = (data: unknown, status = 200) => ({ data, response: new Response(null, { status }) });
const failed = () => ({ error: { code: "InvalidRequest" }, response: new Response(null, { status: 400 }) });
const conditionsPanel = (host: HTMLElement) => el(host, "section[aria-label=Conditions]");
const barButton = (host: HTMLElement, label: string) =>
    [...conditionsPanel(host).querySelectorAll<HTMLButtonElement>("button")].find((item) => item.textContent === label);
const dialogButton = (label: string) =>
    [...document.querySelectorAll<HTMLButtonElement>("[role=dialog] button, [role=alertdialog] button")].find(
        (item) => item.textContent === label,
    )!;
const openSettings = async (host: HTMLElement) => {
    const trigger = el<HTMLButtonElement>(host, '[data-actions] button[aria-label="Settings"]');
    await act(async () => {
        trigger.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0 }));
        trigger.click();
    });
};
const toggle = (label: string) =>
    act(async () =>
        [
            ...document.querySelectorAll<HTMLButtonElement>(
                "[role=dialog] button, [data-radix-popper-content-wrapper] button",
            ),
        ]
            .find((item) => item.textContent === label)!
            .click(),
    );
afterEach(() => {
    commands.POST.mockReset();
    commands.PUT.mockReset();
});

it("offers Save and Revert while a saved Shelf differs, and Revert returns to the saved values", async () => {
    const h = await harness("/shelves/s1");
    try {
        expect(barButton(h.host, "Save")).toBeUndefined();
        await act(async () => conditionsPanel(h.host).querySelector<HTMLButtonElement>("#shelf-panel-flat")!.click());
        expect(grid.source).toMatchObject({ scope: { recursive: false } });
        expect(barButton(h.host, "Save")).toBeDefined();
        await act(async () => barButton(h.host, "Revert")!.click());
        expect(grid.source).toEqual({ kind: "shelf", scope: trips.scope, filter: trips.filter });
        expect(barButton(h.host, "Save")).toBeUndefined();
    } finally {
        await h.dispose();
    }
});

it("saves a saved Shelf whole, and keeps the changes when saving fails", async () => {
    const h = await harness("/shelves/s1");
    try {
        await act(async () => conditionsPanel(h.host).querySelector<HTMLButtonElement>("#shelf-panel-flat")!.click());
        commands.PUT.mockResolvedValueOnce(failed());
        await act(async () => barButton(h.host, "Save")!.click());
        expect(barButton(h.host, "Save")).toBeDefined();
        expect(grid.source).toMatchObject({ scope: { recursive: false } });
        const saved: Shelf = { ...trips, scope: { ...trips.scope, recursive: false } };
        commands.PUT.mockResolvedValueOnce(ok(saved));
        await act(async () => barButton(h.host, "Save")!.click());
        expect(commands.PUT).toHaveBeenLastCalledWith("/shelves/{shelfId}", {
            params: { path: { shelfId: "s1" } },
            body: { name: "Trips", type: "normal", scope: saved.scope, filter: trips.filter, display: trips.display },
        });
        await wait(() => expect(barButton(h.host, "Save")).toBeUndefined());
        expect(grid.source).toMatchObject({ scope: { recursive: false } });
    } finally {
        await h.dispose();
    }
});

it("asks before leaving a saved Shelf with changes, but not when only the viewer moves", async () => {
    const h = await harness("/shelves/s1");
    try {
        await act(async () => h.router.navigate({ href: "/browse/photos" }));
        await wait(() => expect(h.router.state.location.pathname).toBe("/browse/photos"));
        await act(async () => h.router.navigate({ href: "/shelves/s1" }));
        await wait(() => expect(h.host.querySelector("section[aria-label=Conditions]")).not.toBeNull());
        await act(async () => conditionsPanel(h.host).querySelector<HTMLButtonElement>("#shelf-panel-flat")!.click());
        await act(async () => h.router.navigate({ href: "/shelves/s1?view=photos%2Fx.png" }));
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/s1?view=photos%2Fx.png"));
        expect(document.querySelector("[role=alertdialog]")).toBeNull();
        void h.router.navigate({ href: "/browse/photos" });
        await wait(() =>
            expect(document.querySelector("[role=alertdialog]")?.textContent).toContain("Discard the changes"),
        );
        await act(async () => dialogButton("Keep editing").click());
        await wait(() => expect(document.querySelector("[role=alertdialog]")).toBeNull());
        expect(h.router.state.location.pathname).toBe("/shelves/s1");
        expect(barButton(h.host, "Save")).toBeDefined();
        void h.router.navigate({ href: "/browse/photos" });
        await wait(() => expect(document.querySelector("[role=alertdialog]")).not.toBeNull());
        await act(async () => dialogButton("Discard").click());
        await wait(() => expect(h.router.state.location.pathname).toBe("/browse/photos"));
    } finally {
        await h.dispose();
    }
});

it("asks before reloading or closing only while a saved Shelf has changes", async () => {
    const h = await harness("/shelves/s1");
    const unload = () => {
        const event = new Event("beforeunload", { cancelable: true });
        window.dispatchEvent(event);
        return event.defaultPrevented;
    };
    try {
        expect(unload()).toBe(false);
        await act(async () => conditionsPanel(h.host).querySelector<HTMLButtonElement>("#shelf-panel-flat")!.click());
        expect(unload()).toBe(true);
        await act(async () => barButton(h.host, "Revert")!.click());
        expect(unload()).toBe(false);
    } finally {
        await h.dispose();
    }
});

it("shows a saved Shelf's own values in the settings menu and makes its changes the Shelf's changes to save", async () => {
    const h = await harness("/shelves/s1", (client) =>
        client.setQueryData(shelvesQuery.queryKey, {
            shelves: [{ ...trips, display: { wide: { view: "grid", tileSize: 5 } } } satisfies Shelf],
        }),
    );
    try {
        await openSettings(h.host);
        expect(document.querySelector('[role="slider"]')?.getAttribute("aria-valuenow")).toBe("5");
        await toggle("Fit");
        expect(grid.shape).toBe("fit");
        expect(barButton(h.host, "Save")).toBeDefined();
        commands.PUT.mockResolvedValue(ok(trips));
        await act(async () => barButton(h.host, "Save")!.click());
        expect(commands.PUT.mock.calls[0]?.[1].body.display).toEqual({
            wide: { view: "grid", tileSize: 5, thumbnailShape: "fit" },
        });
    } finally {
        await h.dispose();
    }
});

it("remembers a saved Shelf for the Shelf tab", async () => {
    const h = await harness("/shelves/s1");
    try {
        expect(window.localStorage.getItem("pxna.lastShelf")).toBe('{"id":"s1"}');
    } finally {
        await h.dispose();
    }
});

const timelineShelf: Shelf = {
    ...trips,
    id: "t1",
    name: "Timeline",
    type: "timeline",
    display: {},
};

it("shows a timeline Shelf in the timeline Layout by its type, and a normal Shelf of the same kinds in the grid", async () => {
    const h = await harness("/shelves/t1?view=photos%2Fa.png", (client) =>
        client.setQueryData(shelvesQuery.queryKey, {
            shelves: [timelineShelf, { ...timelineShelf, id: "t2", type: "normal" }],
        }),
    );
    try {
        expect(h.host.querySelector("[data-timeline-grid]")).not.toBeNull();
        expect(h.host.querySelector("[data-grid]")).toBeNull();
        expect(h.host.querySelector("[data-timeline-viewer]")?.textContent).toContain("photos/a.png");
        expect(h.host.querySelector('[data-actions] button[aria-label="Refresh now"]')).not.toBeNull();
        await act(async () => h.router.navigate({ href: "/shelves/t2" }));
        await wait(() => expect(h.host.querySelector("[data-grid]")).not.toBeNull());
        expect(h.host.querySelector("[data-timeline-grid]")).toBeNull();
    } finally {
        await h.dispose();
    }
});

it("writes the month being viewed into the URL without pushing onto history", async () => {
    const h = await harness("/shelves/t1?month=2024-05", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [timelineShelf] }),
    );
    try {
        const length = h.router.history.length;
        await act(async () => timelineGrid.onVisibleMonth?.("2024-03"));
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/t1?month=2024-03"));
        expect(h.router.history.length).toBe(length);
    } finally {
        await h.dispose();
    }
});

it("rereads from the month in the URL when going back after choosing a month", async () => {
    const h = await harness("/shelves/t1?month=2025-02", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [timelineShelf] }),
    );
    try {
        expect(timelineGrid.anchor).toMatchObject({ kind: "month", month: "2025-02" });
        await act(async () => shell.shelf?.months?.onSelectMonth("2024-05"));
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/t1?month=2024-05"));
        expect(timelineGrid.anchor).toMatchObject({ kind: "month", month: "2024-05" });
        h.router.history.back();
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/t1?month=2025-02"));
        await wait(() => expect(timelineGrid.anchor).toMatchObject({ kind: "month", month: "2025-02" }));
        // The month written while scrolling does not move the range.
        await act(async () => timelineGrid.onVisibleMonth?.("2024-11"));
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/t1?month=2024-11"));
        expect(timelineGrid.anchor).toMatchObject({ kind: "month", month: "2025-02" });
    } finally {
        await h.dispose();
    }
});

it("shows aggregation in the Libraries of the locations, and starts it from Refresh now", async () => {
    commands.POST.mockResolvedValue(ok({ operations: [] }));
    const h = await harness("/shelves/t1", (client) => {
        client.setQueryData(shelvesQuery.queryKey, {
            shelves: [
                { ...timelineShelf, scope: { ...timelineShelf.scope, locations: [{ libraryId: "photos", path: "/" }] } },
            ],
        });
        client.setQueryData(timelineStatusQuery(["photos"]).queryKey, [
            { libraryId: "photos", running: true, processedFiles: 12 },
        ] as never);
    });
    try {
        expect(h.host.querySelector("[data-timeline-grid]")).not.toBeNull();
        expect(h.host.textContent).toContain("Aggregating… 12 files processed.");
        await act(async () => el<HTMLButtonElement>(h.host, '[data-actions] button[aria-label="Refresh now"]').click());
        expect(commands.POST).toHaveBeenCalledWith("/timeline/scans", { body: { libraryIds: ["photos"] } });
    } finally {
        await h.dispose();
    }
});

const radio = (value: string) => document.querySelector<HTMLElement>(`[role="radio"][value="${value}"]`) as HTMLElement;

it("lists from a node with the Shelf's other conditions, and the tree highlights it", async () => {
    const withExcludes: Shelf = {
        ...trips,
        scope: { ...trips.scope, excludes: [{ libraryId: "photos", path: "/old" }] },
    };
    const h = await harness("/shelves/s1?node=photos%2Ftrips%2Fa", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [withExcludes] }),
    );
    try {
        expect(grid.source).toEqual({
            kind: "shelf",
            scope: { ...withExcludes.scope, locations: [{ libraryId: "photos", path: "/trips/a" }] },
            filter: trips.filter,
        });
        expect(shell.shelf?.nodes).toMatchObject({
            locations: trips.scope.locations,
            excludes: [{ libraryId: "photos", path: "/old" }],
            node: { libraryId: "photos", path: "/trips/a" },
        });
        // The Shelf's row lists every location again.
        await act(async () => h.router.navigate({ href: "/shelves/s1" }));
        await wait(() =>
            expect(grid.source).toEqual({ kind: "shelf", scope: withExcludes.scope, filter: trips.filter }),
        );
        expect(shell.shelf?.nodes?.node).toBeUndefined();
    } finally {
        await h.dispose();
    }
});

it("pushes a pressed node onto history, and keeps the changes while moving between nodes", async () => {
    const h = await harness("/shelves/s1");
    try {
        await act(async () =>
            (conditionsPanel(h.host).querySelector<HTMLButtonElement>("#shelf-panel-flat") as HTMLElement).click(),
        );
        const length = h.router.history.length;
        await act(async () => shell.shelf?.nodes?.onSelect({ libraryId: "videos", path: "/a b" }));
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/s1?node=videos%2Fa+b"));
        expect(h.router.history.length).toBe(length + 1);
        expect(document.querySelector("[role=alertdialog]")).toBeNull();
        expect(barButton(h.host, "Save")).toBeDefined();
        expect(grid.source).toMatchObject({
            scope: { locations: [{ libraryId: "videos", path: "/a b" }], recursive: false },
        });
    } finally {
        await h.dispose();
    }
});

it("moves to a folder or an archive opened in the listing of a normal Shelf as a node", async () => {
    const h = await harness("/shelves/s1");
    try {
        await act(async () => (h.host.querySelector<HTMLButtonElement>("[data-folder]") as HTMLElement).click());
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/s1?node=photos%2Fvideos%2Fsub"));
        await act(async () => (h.host.querySelector<HTMLButtonElement>("[data-archive]") as HTMLElement).click());
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/s1?node=videos%2Fbook.zip"));
    } finally {
        await h.dispose();
    }
});

it("has no tree and no node in a timeline Shelf", async () => {
    const h = await harness("/shelves/t1?node=photos%2Fa", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [timelineShelf] }),
    );
    try {
        expect(shell.shelf?.nodes).toBeUndefined();
        expect(h.host.querySelector("[data-timeline-grid]")).not.toBeNull();
        expect(shell.shelf?.months).toBeDefined();
    } finally {
        await h.dispose();
    }
});

it("changes the Shelf type in the draft, narrowing the kinds of a timeline Shelf, and saves it with the Shelf", async () => {
    const mixed: Shelf = { ...trips, filter: { kinds: ["folder", "image"] } };
    const h = await harness("/shelves/s1?node=photos%2Ftrips", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [mixed] }),
    );
    try {
        expect(radio("normal").getAttribute("aria-checked")).toBe("true");
        await act(async () => radio("timeline").click());
        expect(radio("timeline").getAttribute("aria-checked")).toBe("true");
        expect(barButton(h.host, "Save")).toBeDefined();
        await wait(() => expect(h.host.querySelector("[data-timeline-grid]")).not.toBeNull());
        // A timeline Shelf leaves its node.
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/s1"));
        commands.PUT.mockResolvedValue(ok({ ...mixed, type: "timeline" }));
        await act(async () => (barButton(h.host, "Save") as HTMLElement).click());
        expect(commands.PUT.mock.calls.at(-1)?.[1].body).toMatchObject({
            type: "timeline",
            filter: { kinds: ["image"] },
        });
    } finally {
        await h.dispose();
    }
    const none = await harness("/shelves/s1", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [{ ...trips, filter: {} }] }),
    );
    try {
        await act(async () => radio("timeline").click());
        expect(none.host.querySelector("[data-timeline-grid]")).not.toBeNull();
        commands.PUT.mockResolvedValue(ok(trips));
        await act(async () => (barButton(none.host, "Save") as HTMLElement).click());
        expect(commands.PUT.mock.calls.at(-1)?.[1].body.filter).toEqual({ kinds: ["image", "video"] });
        // Back to normal keeps the kinds and the saved Layout.
        await act(async () => radio("normal").click());
        expect(none.host.querySelector("[data-grid]")).not.toBeNull();
    } finally {
        await none.dispose();
    }
});

it("adds a folder to the draft's excluded places from a menu, once, and leaves it out of the listing", async () => {
    const h = await harness("/shelves/s1");
    try {
        const ignore = shell.shelf?.nodes?.ignore;
        expect(ignore).toBeDefined();
        await act(async () => ignore?.({ libraryId: "photos", path: "/trips/old" }));
        expect(grid.source).toMatchObject({ scope: { excludes: [{ libraryId: "photos", path: "/trips/old" }] } });
        expect(barButton(h.host, "Save")).toBeDefined();
        await act(async () => shell.shelf?.nodes?.ignore?.({ libraryId: "photos", path: "/trips/old" }));
        expect(grid.source).toMatchObject({ scope: { excludes: [{ libraryId: "photos", path: "/trips/old" }] } });
        commands.PUT.mockResolvedValue(ok(trips));
        await act(async () => (barButton(h.host, "Save") as HTMLElement).click());
        expect(commands.PUT.mock.calls.at(-1)?.[1].body.scope.excludes).toEqual([
            { libraryId: "photos", path: "/trips/old" },
        ]);
        // The ignore list in the panel changes it too.
        await act(async () => barButton(h.host, "Revert")?.click());
    } finally {
        await h.dispose();
    }
});

it("opens a Shelf just created with its conditions panel unfolded, once", async () => {
    requestPanelUnfold("s1");
    const h = await harness("/shelves/s1");
    try {
        expect(shell.shelf?.entering).toBe(true);
    } finally {
        await h.dispose();
    }
    const again = await harness("/shelves/s1");
    try {
        expect(shell.shelf?.entering).toBe(false);
    } finally {
        await again.dispose();
    }
});

it("treats a change of the Shelf type alone as a change: Save and Revert appear, Revert undoes it, and leaving asks first", async () => {
    // The kinds of a timeline Shelf are already images and videos, so only the type differs.
    const h = await harness("/shelves/t1", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [timelineShelf] }),
    );
    try {
        expect(barButton(h.host, "Save")).toBeUndefined();
        await act(async () => radio("normal").click());
        expect(barButton(h.host, "Save")).toBeDefined();
        expect(barButton(h.host, "Revert")).toBeDefined();
        await act(async () => (barButton(h.host, "Revert") as HTMLElement).click());
        expect(barButton(h.host, "Save")).toBeUndefined();
        expect(radio("timeline").getAttribute("aria-checked")).toBe("true");

        await act(async () => radio("normal").click());
        void h.router.navigate({ href: "/browse/photos" });
        await wait(() => expect(document.querySelector("[role=alertdialog]")).not.toBeNull());
        await act(async () => dialogButton("Keep editing").click());
        expect(h.router.state.location.pathname).toBe("/shelves/t1");

        commands.PUT.mockResolvedValue(ok({ ...timelineShelf, type: "normal" }));
        await act(async () => (barButton(h.host, "Save") as HTMLElement).click());
        expect(commands.PUT.mock.calls.at(-1)?.[1].body).toMatchObject({ type: "normal" });
        await wait(() => expect(barButton(h.host, "Save")).toBeUndefined());
        expect(radio("normal").getAttribute("aria-checked")).toBe("true");
    } finally {
        await h.dispose();
    }
});

const searchBar = (host: HTMLElement) => host.querySelector<HTMLElement>("section[aria-label=Search]");
const nameField = (host: HTMLElement) =>
    host.querySelector<HTMLInputElement>('section[aria-label=Search] input[aria-label="Search names"]');
const typeTerms = async (host: HTMLElement, value: string) => {
    const input = nameField(host)!;
    await act(async () => {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
        input.dispatchEvent(new Event("input", { bubbles: true }));
    });
};
const pause = (ms: number) =>
    act(async () => {
        await new Promise((done) => setTimeout(done, ms));
    });
const shelfListed = (shelf: Shelf, filter: Shelf["filter"], scope: Partial<Shelf["scope"]> = {}) => ({
    kind: "shelf",
    scope: { ...shelf.scope, ...scope },
    filter,
});

it("opens the search bar from the toolbar's button or with /, focuses its name field, and lists the Shelf as it is until it has a condition", async () => {
    const h = await harness("/shelves/s1");
    try {
        expect(searchBar(h.host)).toBeNull();
        await act(async () => el<HTMLButtonElement>(h.host, "[data-search]").click());
        expect(searchBar(h.host)).not.toBeNull();
        expect(document.activeElement).toBe(nameField(h.host));
        expect(grid.source).toEqual(shelfListed(trips, trips.filter));
        // `/` while the bar is open focuses the field again.
        await act(async () => (document.activeElement as HTMLElement).blur());
        await key("/");
        expect(document.activeElement).toBe(nameField(h.host));
        expect(h.router.state.location.href).toBe("/shelves/s1");
        // Whitespace-only terms are none.
        await typeTerms(h.host, "   ");
        await pause(350);
        expect(h.router.state.location.href).toBe("/shelves/s1");
        expect(grid.source).toEqual(shelfListed(trips, trips.filter));
    } finally {
        await h.dispose();
    }
});

it("keeps the Scope and joins the terms, the tag words, and the kinds of the Shelf and the search so both hold", async () => {
    const cats: Shelf = {
        ...trips,
        id: "c1",
        filter: { query: "cat", tags: ["a"], kinds: ["image", "video"] },
    };
    const h = await harness("/shelves/c1?q=dog&tag=b&kind=video", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [cats] }),
    );
    try {
        expect(searchBar(h.host)).not.toBeNull();
        expect(nameField(h.host)?.value).toBe("dog");
        expect(grid.source).toEqual(shelfListed(cats, { query: "cat dog", tags: ["a", "b"], kinds: ["video"] }));
        // The Shelf's own conditions in the panel are not the search's.
        expect(barButton(h.host, "Save")).toBeUndefined();
    } finally {
        await h.dispose();
    }
});

it("offers no rating choice when the Shelf has one, and only the Shelf's kinds when it names kinds", async () => {
    const rated: Shelf = { ...trips, id: "r1", filter: { rating: "good", kinds: ["image", "video"] } };
    const h = await harness("/shelves/r1?q=x&rating=bad&kind=folder", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [rated] }),
    );
    try {
        const bar = searchBar(h.host)!;
        expect(bar.querySelector('[role="radiogroup"]')).toBeNull();
        expect([...bar.querySelectorAll('[id^="search-kind-"]')].map((item) => item.id)).toEqual([
            "search-kind-image",
            "search-kind-video",
        ]);
        // A rating and a kind that the bar does not offer cannot widen the Shelf from the URL either.
        expect(grid.source).toEqual(shelfListed(rated, { query: "x", rating: "good", kinds: ["image", "video"] }));
    } finally {
        await h.dispose();
    }
    const open = await harness("/shelves/s1?q=x");
    try {
        const bar = searchBar(open.host)!;
        expect(bar.querySelector('[role="radiogroup"]')).not.toBeNull();
        expect(bar.querySelectorAll('[id^="search-kind-"]')).toHaveLength(2);
    } finally {
        await open.dispose();
    }
});

it("narrows what a node lists, keeping the Scope's choices and the Shelf's other conditions", async () => {
    const h = await harness("/shelves/s1?node=photos%2Ftrips%2Fa&q=x&tag=b");
    try {
        expect(grid.source).toEqual(
            shelfListed(
                trips,
                { query: "x", tags: ["b"], kinds: ["image", "video"] },
                {
                    locations: [{ libraryId: "photos", path: "/trips/a" }],
                },
            ),
        );
    } finally {
        await h.dispose();
    }
});

it("puts the terms in the URL after 300 ms and the other conditions at once, replacing the URL without pushing", async () => {
    const h = await harness("/shelves/s1?node=photos%2Ftrips");
    try {
        await key("/");
        const length = h.router.history.length;
        await typeTerms(h.host, "clip");
        expect(h.router.state.location.href).toBe("/shelves/s1?node=photos%2Ftrips");
        await pause(350);
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/s1?node=photos%2Ftrips&q=clip"));
        await act(async () => el<HTMLElement>(h.host, "#search-tag-a").click());
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/s1?node=photos%2Ftrips&q=clip&tag=a"));
        expect(h.router.history.length).toBe(length);
        // A search is not a change of the Shelf, so nothing asks to save or to discard.
        expect(barButton(h.host, "Save")).toBeUndefined();
        void h.router.navigate({ href: "/browse/photos" });
        await wait(() => expect(h.router.state.location.pathname).toBe("/browse/photos"));
        expect(document.querySelector("[role=alertdialog]")).toBeNull();
    } finally {
        await h.dispose();
    }
});

it("keeps the draft while a search narrows it, and the search never becomes part of the draft", async () => {
    const h = await harness("/shelves/s1?q=clip");
    try {
        await act(async () => conditionsPanel(h.host).querySelector<HTMLButtonElement>("#shelf-panel-flat")!.click());
        expect(grid.source).toEqual(shelfListed(trips, { ...trips.filter, query: "clip" }, { recursive: false }));
        commands.PUT.mockResolvedValue(ok(trips));
        await act(async () => barButton(h.host, "Save")!.click());
        expect(commands.PUT.mock.calls.at(-1)?.[1].body.filter).toEqual(trips.filter);
    } finally {
        await h.dispose();
    }
});

it("closes the bar and clears the search with ×, and when another node or Shelf is opened, and back opens it again from the URL", async () => {
    const h = await harness("/shelves/s1?node=photos%2Ftrips&q=clip", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [trips, { ...trips, id: "s2", name: "Other" }] }),
    );
    try {
        expect(searchBar(h.host)).not.toBeNull();
        await act(async () => el<HTMLElement>(h.host, '[aria-label="Close search"]').click());
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/s1?node=photos%2Ftrips"));
        expect(searchBar(h.host)).toBeNull();
        expect(grid.source).toEqual(
            shelfListed(trips, trips.filter, { locations: [{ libraryId: "photos", path: "/trips" }] }),
        );

        await act(async () => h.router.navigate({ href: "/shelves/s1?node=photos%2Ftrips&q=clip" }));
        await wait(() => expect(searchBar(h.host)).not.toBeNull());
        await act(async () => shell.shelf?.nodes?.onSelect({ libraryId: "videos", path: "/a" }));
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/s1?node=videos%2Fa"));
        expect(searchBar(h.host)).toBeNull();
        h.router.history.back();
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/s1?node=photos%2Ftrips&q=clip"));
        expect(searchBar(h.host)).not.toBeNull();
        expect(nameField(h.host)?.value).toBe("clip");

        await act(async () => h.router.navigate({ href: "/shelves/s2" }));
        await wait(() => expect(h.router.state.location.pathname).toBe("/shelves/s2"));
        expect(searchBar(h.host)).toBeNull();
    } finally {
        await h.dispose();
    }
});

it("narrows a timeline Shelf's months and viewer too, and offers only images and videos", async () => {
    const h = await harness("/shelves/t1?view=photos%2Fa.png&q=sea", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [timelineShelf] }),
    );
    try {
        expect(h.host.querySelector("[data-timeline-viewer]")?.textContent).toContain('"query":"sea"');
        expect(searchBar(h.host)?.querySelectorAll('[id^="search-kind-"]')).toHaveLength(2);
        expect(shell.shelf?.months).toBeDefined();
    } finally {
        await h.dispose();
    }
});

it("drops the selection when a search condition changes even though joining it leaves the Filter as it was", async () => {
    const tagged: Shelf = { ...trips, id: "g1", filter: { tags: ["a"] } };
    const h = await harness("/shelves/g1", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [tagged] }),
    );
    try {
        await act(async () => el(h.host, "[data-grid]").click());
        expect(h.host.querySelector("footer")?.textContent).toBe("1");
        // The tag the Shelf already has is deduplicated by the join, so the listed Filter is the Shelf's own.
        await act(async () => h.router.navigate({ href: "/shelves/g1?tag=a" }));
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/g1?tag=a"));
        expect(grid.source).toEqual(shelfListed(tagged, tagged.filter));
        expect(h.host.querySelector("footer")?.textContent).toBe("0");
    } finally {
        await h.dispose();
    }
});

/// The folder metadata of `GET /libraries/{libraryId}/entries/metadata`: a folder of a writable Library, or one that is read-only.
function answerFolders(readonly = false) {
    commands.GET.mockImplementation(async (route: string, options: { params: { query: { path: string } } }) => {
        if (!route.endsWith("/metadata")) throw new Error(`not mocked: ${route}`);
        const path = options.params.query.path;
        return ok({ entry: { path, name: path.split("/").at(-1), kind: "folder", metadata: { size: 0, readonly } } });
    });
}
const toolbar = (host: HTMLElement) => el(host, "[data-actions]");
const toolbarButton = (host: HTMLElement, label: string) =>
    toolbar(host).querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`);
const fileInputs = (host: HTMLElement) => toolbar(host).querySelectorAll<HTMLInputElement>('input[type="file"]');
const chord = (init: KeyboardEventInit) =>
    act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, ...init }));
    });

it("puts a new folder, a paste, and an upload into the node a normal Shelf has open", async () => {
    answerFolders();
    const h = await harness("/shelves/s1?node=photos%2Ftrips%2Fa");
    try {
        await wait(() => expect(toolbarButton(h.host, "New folder")?.disabled).toBe(false));
        expect(toolbarButton(h.host, "Paste")?.disabled).toBe(false);
        await act(async () => need(toolbarButton(h.host, "Paste")).click());
        expect(commands.transfer.paste).toHaveBeenLastCalledWith({ libraryId: "photos", path: "/trips/a" });
        await chord({ key: "v", ctrlKey: true });
        expect(commands.transfer.paste).toHaveBeenCalledTimes(2);
        // The upload button and the keys go into the node as well.
        const files = need(fileInputs(h.host)[0]);
        expect(files.disabled).toBe(false);
        Object.defineProperty(files, "files", { value: [new File(["x"], "x.png")], configurable: true });
        await act(async () => files.dispatchEvent(new Event("change", { bubbles: true })));
        expect(commands.transfer.upload).toHaveBeenLastCalledWith([expect.objectContaining({ path: "x.png" })], {
            libraryId: "photos",
            path: "/trips/a",
        });
        // A new folder is made in the node's Library, under the node.
        commands.POST.mockResolvedValue(ok({ entry: { path: "/trips/a/made", name: "made", kind: "folder" } }, 201));
        await chord({ key: "N", code: "KeyN", altKey: true, shiftKey: true });
        await wait(() => expect(document.querySelector('[role="dialog"]')?.textContent).toContain("/trips/a"));
        const input = need(document.querySelector<HTMLInputElement>('input[aria-label="Name"]'));
        await act(async () => {
            need(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set).call(input, "made");
            input.dispatchEvent(new Event("input", { bubbles: true }));
        });
        await act(async () =>
            need(document.querySelector<HTMLButtonElement>('[role="dialog"] button[type="submit"]')).click(),
        );
        await wait(() =>
            expect(commands.POST).toHaveBeenCalledWith("/libraries/{libraryId}/entries/folders", {
                params: { path: { libraryId: "photos" } },
                body: { path: "/trips/a/made", createParents: false },
            }),
        );
    } finally {
        await h.dispose();
    }
});

it("offers no new folder, paste, or upload on the Shelf's row, in a timeline Shelf, in a read-only Library's node, or on a narrow screen", async () => {
    answerFolders();
    const row = await harness("/shelves/s1");
    try {
        expect(toolbarButton(row.host, "New folder")).toBeNull();
        expect(toolbarButton(row.host, "Paste")).toBeNull();
        expect(fileInputs(row.host).length).toBe(0);
        await chord({ key: "v", ctrlKey: true });
        await chord({ key: "N", code: "KeyN", altKey: true, shiftKey: true });
        expect(commands.transfer.paste).not.toHaveBeenCalled();
        expect(document.querySelector('[role="dialog"]')).toBeNull();
    } finally {
        await row.dispose();
    }
    const timeline = await harness("/shelves/t1", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [timelineShelf] }),
    );
    try {
        expect(toolbarButton(timeline.host, "New folder")).toBeNull();
        expect(toolbarButton(timeline.host, "Paste")).toBeNull();
        expect(fileInputs(timeline.host).length).toBe(0);
    } finally {
        await timeline.dispose();
    }
    // A node in a read-only Library is a folder where nothing can be put.
    const readonly = await harness("/shelves/s1?node=videos%2Fa");
    try {
        expect(toolbarButton(readonly.host, "New folder")?.disabled).toBe(true);
        expect(toolbarButton(readonly.host, "Paste")?.disabled).toBe(true);
        expect(fileInputs(readonly.host)[0]?.disabled).toBe(true);
        await chord({ key: "v", ctrlKey: true });
        expect(commands.transfer.paste).not.toHaveBeenCalled();
    } finally {
        await readonly.dispose();
    }
    const narrow = await harness("/shelves/s1?node=photos%2Ftrips%2Fa", undefined, {}, true);
    try {
        expect(toolbarButton(narrow.host, "New folder")).toBeNull();
        expect(fileInputs(narrow.host).length).toBe(0);
    } finally {
        await narrow.dispose();
    }
});

it("keeps the node as the current folder while a search is open in it", async () => {
    answerFolders();
    const h = await harness("/shelves/s1?node=photos%2Ftrips%2Fa&q=clip");
    try {
        await wait(() => expect(toolbarButton(h.host, "Paste")?.disabled).toBe(false));
        await act(async () => need(toolbarButton(h.host, "Paste")).click());
        expect(commands.transfer.paste).toHaveBeenLastCalledWith({ libraryId: "photos", path: "/trips/a" });
    } finally {
        await h.dispose();
    }
});

it("gives the listing the node as the current folder, and lets Entries be dragged only where a tree and folder tiles take them", async () => {
    answerFolders();
    const node = await harness("/shelves/s1?node=photos%2Ftrips%2Fa");
    try {
        expect(grid.actions).toMatchObject({
            crossLibrary: true,
            drag: true,
            destination: { libraryId: "photos", path: "/trips/a" },
        });
        expect(grid.actions?.readonlyLibrary?.("videos")).toBe(true);
        expect(grid.actions?.readonlyLibrary?.("photos")).toBe(false);
        await wait(() => expect(grid.actions?.canCreate).toBe(true));
    } finally {
        await node.dispose();
    }
    const row = await harness("/shelves/s1");
    try {
        expect(grid.actions).toMatchObject({ crossLibrary: true, drag: true, canCreate: false });
        expect(grid.actions?.destination).toBeUndefined();
    } finally {
        await row.dispose();
    }
    const timeline = await harness("/shelves/t1", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [timelineShelf] }),
    );
    try {
        expect(grid.actions).toMatchObject({ crossLibrary: true, drag: false, canCreate: false });
        expect(grid.actions?.destination).toBeUndefined();
    } finally {
        await timeline.dispose();
    }
});

it("keeps the node in the URL and offers nothing to put in it when it no longer names a folder", async () => {
    commands.GET.mockResolvedValue({ error: { code: "NotFound" }, response: new Response(null, { status: 404 }) });
    const h = await harness("/shelves/s1?node=photos%2Ftrips%2Fgone");
    try {
        await wait(() => expect(grid.actions?.canCreate).toBe(false));
        expect(h.router.state.location.href).toBe("/shelves/s1?node=photos%2Ftrips%2Fgone");
        expect(shell.shelf?.nodes?.node).toEqual({ libraryId: "photos", path: "/trips/gone" });
        expect(grid.source).toMatchObject({ scope: { locations: [{ libraryId: "photos", path: "/trips/gone" }] } });
        expect(toolbarButton(h.host, "New folder")?.disabled).toBe(true);
        expect(toolbarButton(h.host, "Paste")?.disabled).toBe(true);
        expect(fileInputs(h.host)[0]?.disabled).toBe(true);
    } finally {
        await h.dispose();
    }
});

it("shows the buttons disabled and does nothing for the keys in a node whose folder is read-only", async () => {
    answerFolders(true);
    const h = await harness("/shelves/s1?node=photos%2Ftrips%2Flocked");
    try {
        await wait(() => expect(commands.GET).toHaveBeenCalled());
        await wait(() => expect(grid.actions?.destination).toEqual({ libraryId: "photos", path: "/trips/locked" }));
        await act(async () => {
            await new Promise((resolve) => setTimeout(resolve, 30));
        });
        expect(grid.actions?.canCreate).toBe(false);
        expect(toolbarButton(h.host, "New folder")?.disabled).toBe(true);
        expect(toolbarButton(h.host, "Paste")?.disabled).toBe(true);
        expect(fileInputs(h.host)[0]?.disabled).toBe(true);
        await chord({ key: "v", ctrlKey: true });
        await chord({ key: "N", code: "KeyN", altKey: true, shiftKey: true });
        expect(commands.transfer.paste).not.toHaveBeenCalled();
        expect(document.querySelector('[role="dialog"]')).toBeNull();
    } finally {
        await h.dispose();
    }
});

it("offers nothing to put in the node as soon as a read of its folder fails, before the retries end", async () => {
    answerFolders();
    const h = await harness("/shelves/s1?node=photos%2Ftrips%2Fa");
    try {
        await wait(() => expect(toolbarButton(h.host, "New folder")?.disabled).toBe(false));
        expect(grid.actions?.canCreate).toBe(true);
        // The node is deleted: the next read answers 404, and the query retries after a second, keeping its old data meanwhile.
        commands.GET.mockResolvedValue({ error: { code: "NotFound" }, response: new Response(null, { status: 404 }) });
        await act(async () => {
            void h.router.options.context.queryClient.invalidateQueries({ queryKey: ["folder", "photos", "/trips/a"] });
        });
        await wait(() => expect(grid.actions?.canCreate).toBe(false));
        expect(h.router.state.location.href).toBe("/shelves/s1?node=photos%2Ftrips%2Fa");
        expect(toolbarButton(h.host, "New folder")?.disabled).toBe(true);
        expect(toolbarButton(h.host, "Paste")?.disabled).toBe(true);
        expect(fileInputs(h.host)[0]?.disabled).toBe(true);
        expect(fileInputs(h.host)[1]?.disabled).toBe(true);
        await chord({ key: "v", ctrlKey: true });
        await chord({ key: "N", code: "KeyN", altKey: true, shiftKey: true });
        expect(commands.transfer.paste).not.toHaveBeenCalled();
        expect(document.querySelector('[role="dialog"]')).toBeNull();
    } finally {
        await h.dispose();
    }
});

it("drops the month from the URL when the type changes to normal, keeping the search and the node, and drops the node when it changes to timeline", async () => {
    const h = await harness("/shelves/t1?month=2024-05&q=cat&view=photos%2Fa.png", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [timelineShelf] }),
    );
    try {
        await act(async () => radio("normal").click());
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/t1?q=cat"));
        const length = h.router.history.length;
        await act(async () => radio("timeline").click());
        // Nothing in the URL changes: there is no node to drop and no month to drop.
        expect(h.router.state.location.href).toBe("/shelves/t1?q=cat");
        expect(h.router.history.length).toBe(length);
    } finally {
        await h.dispose();
    }
    const withNode = await harness("/shelves/t1?node=photos%2Ftrips&month=2024-05", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [timelineShelf] }),
    );
    try {
        await act(async () => radio("normal").click());
        await wait(() => expect(withNode.router.state.location.href).toBe("/shelves/t1?node=photos%2Ftrips"));
        await act(async () => radio("timeline").click());
        await wait(() => expect(withNode.router.state.location.href).toBe("/shelves/t1"));
    } finally {
        await withNode.dispose();
    }
});

it("opens the search bar of a folder for the move that asked for it, and not for a later visit after the move was cancelled", async () => {
    const h = await harness("/shelves/s1");
    try {
        const go = (libraryId: string, path: string) =>
            act(async () => searchInFolder((options) => h.router.navigate(options), libraryId, path));
        await act(async () => el<HTMLButtonElement>(conditionsPanel(h.host), "#shelf-panel-flat").click());
        // The dialog that asks whether to discard the changes is answered with cancel.
        await go("photos", "/trips");
        await wait(() => expect(document.querySelector("[role=alertdialog]")).not.toBeNull());
        await act(async () => dialogButton("Keep editing").click());
        await wait(() => expect(document.querySelector("[role=alertdialog]")).toBeNull());
        expect(h.router.state.location.pathname).toBe("/shelves/s1");
        // A later visit to that folder does not open the bar.
        await act(async () => h.router.navigate({ href: "/shelves/s1" }));
        await act(async () => dialogButton("Discard")?.click());
        await act(async () => h.router.navigate({ href: "/browse/photos/trips", ignoreBlocker: true }));
        await wait(() => expect(h.router.state.location.pathname).toBe("/browse/photos/trips"));
        await wait(() => expect(h.host.querySelector("[data-grid]")).not.toBeNull());
        expect(searchBar(h.host)).toBeNull();
        // Choosing it again after a cancel, and answering with discard, opens the bar at the folder.
        await act(async () => h.router.navigate({ href: "/shelves/s1" }));
        await act(async () => el<HTMLButtonElement>(conditionsPanel(h.host), "#shelf-panel-flat").click());
        await go("photos", "/trips");
        await wait(() => expect(document.querySelector("[role=alertdialog]")).not.toBeNull());
        await act(async () => dialogButton("Discard").click());
        await wait(() => expect(h.router.state.location.pathname).toBe("/browse/photos/trips"));
        await wait(() => expect(searchBar(h.host)).not.toBeNull());
        expect(document.activeElement).toBe(nameField(h.host));
    } finally {
        await h.dispose();
    }
});

it('disables "Also look inside archives" in the conditions panel while subfolders are not included, keeping its value, and does not count that as a change', async () => {
    for (const narrow of [false, true]) {
        for (const type of ["normal", "timeline"] as const) {
            const saved: Shelf = {
                ...trips,
                id: "f1",
                type,
                scope: { ...trips.scope, recursive: false, insideArchives: true },
                filter: { kinds: ["image", "video"] },
            };
            const h = await harness(
                "/shelves/f1",
                (client) => client.setQueryData(shelvesQuery.queryKey, { shelves: [saved] }),
                {},
                narrow,
            );
            try {
                const archivesBox = () => el<HTMLElement>(conditionsPanel(h.host), "#shelf-panel-archives");
                const flatBox = () => el<HTMLElement>(conditionsPanel(h.host), "#shelf-panel-flat");
                expect(archivesBox().hasAttribute("disabled")).toBe(true);
                expect(archivesBox().getAttribute("aria-checked")).toBe("false");
                // Showing it as disabled changes nothing: there is no Save or Revert.
                expect(barButton(h.host, "Save")).toBeUndefined();
                // Including subfolders brings the kept value back, as a change.
                await act(async () => flatBox().click());
                expect(archivesBox().hasAttribute("disabled")).toBe(false);
                expect(archivesBox().getAttribute("aria-checked")).toBe("true");
                expect(barButton(h.host, "Save")).toBeDefined();
                // Turning it off again leaves the draft as the Shelf is, so it is no change.
                await act(async () => flatBox().click());
                expect(archivesBox().hasAttribute("disabled")).toBe(true);
                expect(archivesBox().getAttribute("aria-checked")).toBe("false");
                expect(barButton(h.host, "Save")).toBeUndefined();
                await act(async () => flatBox().click());
                commands.PUT.mockResolvedValue(ok(saved));
                await act(async () => (barButton(h.host, "Save") as HTMLElement).click());
                expect(commands.PUT.mock.calls.at(-1)?.[1].body.scope).toMatchObject({
                    recursive: true,
                    insideArchives: true,
                });
            } finally {
                await h.dispose();
            }
        }
    }
});
