// @vitest-environment jsdom
import { QueryClientProvider } from "@tanstack/react-query";
import { RouterProvider } from "@tanstack/react-router";
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";

import type { Entry } from "../library/entries";
import { type FolderSetting, folderSettingsQuery } from "../library/folderSettings";
import type { ListingSource } from "../library/listing";
import { preferencesQuery, type SortPreference } from "../library/preferences";
import { librariesQuery } from "../library/queries";
import { tagVocabularyQuery } from "../library/ratingTags";
import type { Selection } from "../library/selection";
import { searchInFolder } from "../library/useSearchBar";
import type { BrowseLocation } from "../location";
import { el } from "../testing/elements";
import { testEntry } from "../testing/entries";
import { entryPage } from "../testing/entryPages";
import { seedFolderSettings, stubMatchMedia } from "../testing/preferences";
import { loadRouterAt } from "../testing/router";

const seen = vi.hoisted(() => ({
    gridSort: undefined as unknown,
    viewerSort: undefined as unknown,
    list: undefined as
        | {
              sort: SortPreference;
              sortSetBy?: string;
              onSort: (sort: SortPreference) => void;
              source: ListingSource;
              place?: (entry: Entry) => string;
              expectIndex?: boolean;
          }
        | undefined,
    grid: undefined as { source: ListingSource; place?: (entry: Entry) => string; expectIndex?: boolean } | undefined,
    viewerSource: undefined as ListingSource | undefined,
}));
const { put, post } = vi.hoisted(() => ({ put: vi.fn(), post: vi.fn() }));
vi.mock("../api/client", async (original) => {
    const actual = await original<typeof import("../api/client")>();
    return { ...actual, api: { ...actual.api, PUT: put, POST: post } };
});
vi.mock("../components/AppShell", () => ({
    AppShell: ({ children, footer, onSearch }: { children: ReactNode; footer: ReactNode; onSearch?: () => void }) => (
        <>
            {children}
            {footer}
            <button type="button" data-search onClick={onSearch}>
                search
            </button>
        </>
    ),
}));
vi.mock("../components/StatusBar", () => ({
    StatusBar: ({ selectedCount }: { selectedCount: number }) => <footer>{selectedCount}</footer>,
}));
vi.mock("../components/Grid", () => ({
    Grid: (props: {
        onOpen: (entry: Entry) => void;
        selection: Selection;
        onSelectionChange: (selection: Selection) => void;
        sort: unknown;
        source: ListingSource;
        place?: (entry: Entry) => string;
        expectIndex?: boolean;
    }) => {
        const { onOpen, selection, onSelectionChange, sort } = props;
        seen.gridSort = sort;
        seen.grid = props;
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
        source,
    }: {
        location: BrowseLocation;
        onChange: (view: string | undefined) => void;
        sort: unknown;
        source: ListingSource;
    }) => {
        seen.viewerSort = sort;
        seen.viewerSource = source;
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

async function harness(href = "/browse/photos/videos", loaded = true, folders: FolderSetting[] = [], narrow = false) {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    const restore = stubMatchMedia(narrow);
    const router = await loadRouterAt(href);
    const client = router.options.context.queryClient;
    seedFolderSettings(client, folders);
    client.setQueryData(tagVocabularyQuery.queryKey, ["sea", "trip"]);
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
        await act(async () => el(h.host, "button").dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
        await wait(() => expect(h.router.state.location.search).toEqual({ view: "clip.mp4" }));
        expect(h.host.querySelector("[data-viewer]")?.textContent).toBe("clip.mp4");
    } finally {
        await h.dispose();
    }
});
it("switches the listing and clears selection when the view changes", async () => {
    const h = await harness();
    try {
        await act(async () => el<HTMLButtonElement>(h.host, "[data-grid]").click());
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
        await act(async () => el<HTMLButtonElement>(h.host, "[data-grid]").click());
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
/// Opens the popover of the wide bar's condition button whose text starts with `label`, unless it is open already.
const openCondition = async (host: HTMLElement, label: string) => {
    const button = [...host.querySelectorAll<HTMLButtonElement>("section[aria-label=Search] button")].find(
        (candidate) => candidate.textContent?.startsWith(label),
    );
    if (button === undefined) throw new Error(`No condition button starts with ${label}`);
    if (button.getAttribute("aria-expanded") !== "true") await act(async () => button.click());
};
const conditionButtons = (host: HTMLElement) =>
    [...host.querySelectorAll<HTMLButtonElement>("section[aria-label=Search] button[aria-haspopup=dialog]")].map(
        (button) => button.textContent,
    );
const slash = () =>
    act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "/", bubbles: true, cancelable: true }));
    });
it("opens the search bar with / outside inputs and dialogs on a wide screen, focuses its name field, and does not move", async () => {
    const h = await harness("/browse/photos/videos");
    try {
        expect(searchBar(h.host)).toBeNull();
        await slash();
        expect(searchBar(h.host)).not.toBeNull();
        expect(document.activeElement).toBe(nameField(h.host));
        expect(h.router.state.location.href).toBe("/browse/photos/videos");
        // Typing a slash into the field does not ask again, and the listing is the folder's while the bar has no condition.
        expect(seen.grid?.source).toEqual({ kind: "folder", libraryId: "photos", path: "/videos" });
    } finally {
        await h.dispose();
    }
});

it("does not open the bar with / while an input or a dialog has the focus, or on a narrow screen", async () => {
    const h = await harness("/browse/photos/videos");
    try {
        const input = document.createElement("input");
        h.host.append(input);
        await act(async () => {
            input.dispatchEvent(new KeyboardEvent("keydown", { key: "/", bubbles: true, cancelable: true }));
        });
        expect(searchBar(h.host)).toBeNull();
        const dialog = document.createElement("div");
        dialog.setAttribute("role", "dialog");
        document.body.append(dialog);
        await slash();
        dialog.remove();
        expect(searchBar(h.host)).toBeNull();
    } finally {
        await h.dispose();
    }
    const narrow = await harness("/browse/photos/videos", true, [], true);
    try {
        await slash();
        expect(searchBar(narrow.host)).toBeNull();
        await act(async () => el<HTMLButtonElement>(narrow.host, "[data-search]").click());
        expect(searchBar(narrow.host)).not.toBeNull();
    } finally {
        await narrow.dispose();
    }
});

it("opens the bar with the search that the URL carries, as after a reload, and lists by it", async () => {
    const h = await harness("/browse/photos/videos?q=cat&rating=none&tag=sea&kind=image&flat=1&archives=1");
    try {
        expect(searchBar(h.host)).not.toBeNull();
        expect(nameField(h.host)?.value).toBe("cat");
        // Each button shows its condition's value; "Do not include subfolders" names the Scope, since the archive choice has no effect with it.
        expect(conditionButtons(h.host)).toEqual([
            "Kinds Image",
            "Rating Unrated",
            "Tags sea",
            "Scope Do not include subfolders",
        ]);
        expect(seen.grid?.source).toEqual({
            kind: "folder",
            libraryId: "photos",
            path: "/videos",
            search: {
                recursive: false,
                // "Also look inside archives" has no effect along with "Do not include subfolders", which the URL still holds.
                insideArchives: false,
                filter: { query: "cat", rating: "none", tags: ["sea"], kinds: ["image"] },
            },
        });
    } finally {
        await h.dispose();
    }
});

it("lists from the folder with its descendants, and the location of each Entry is shown relative to the folder", async () => {
    const h = await harness("/browse/photos/videos?q=cat");
    try {
        expect(seen.grid?.source).toMatchObject({ search: { recursive: true, insideArchives: false } });
        expect(seen.grid?.expectIndex).toBe(true);
        expect(seen.grid?.place?.(testEntry("/videos/a.png"))).toBe(".");
        expect(seen.grid?.place?.(testEntry("/videos/x/y/a.png"))).toBe("x/y");
    } finally {
        await h.dispose();
    }
});

it("puts the terms in the URL after 300 ms and every other condition at once, replacing the URL without pushing", async () => {
    const h = await harness("/browse/photos/videos");
    try {
        await slash();
        const before = h.router.history.length;
        await typeTerms(h.host, "cat");
        expect(h.router.state.location.href).toBe("/browse/photos/videos");
        await act(async () => {
            await new Promise((done) => setTimeout(done, 350));
        });
        await wait(() => expect(h.router.state.location.href).toBe("/browse/photos/videos?q=cat"));
        // A tag and the choice of subfolders are put in the URL as soon as they are chosen.
        await openCondition(h.host, "Tags");
        await act(async () => el<HTMLElement>(document, "#search-tag-sea").click());
        await wait(() => expect(h.router.state.location.href).toBe("/browse/photos/videos?q=cat&tag=sea"));
        await openCondition(h.host, "Scope");
        await act(async () => el<HTMLElement>(document, "#search-flat").click());
        await wait(() => expect(h.router.state.location.href).toBe("/browse/photos/videos?flat=1&q=cat&tag=sea"));
        expect(h.router.history.length).toBe(before);
        expect(seen.grid?.source).toMatchObject({
            search: { recursive: false, filter: { query: "cat", tags: ["sea"] } },
        });
    } finally {
        await h.dispose();
    }
});

it("treats terms that are only whitespace as none, so the listing stays the folder's", async () => {
    const h = await harness("/browse/photos/videos");
    try {
        await slash();
        await typeTerms(h.host, "   ");
        await act(async () => {
            await new Promise((done) => setTimeout(done, 350));
        });
        expect(h.router.state.location.href).toBe("/browse/photos/videos");
        expect(seen.grid?.source).toEqual({ kind: "folder", libraryId: "photos", path: "/videos" });
        await h.router.navigate({ href: "/browse/photos/videos?q=%20%20" });
        await wait(() => expect(searchBar(h.host)).not.toBeNull());
        expect(seen.grid?.source).toEqual({ kind: "folder", libraryId: "photos", path: "/videos" });
    } finally {
        await h.dispose();
    }
});

it('opens the bar of the folder that "Search in this folder" asks for, once it is shown, also when it is the open folder', async () => {
    const h = await harness("/browse/photos/videos?q=cat");
    try {
        await act(async () => searchInFolder((options) => h.router.navigate(options), "photos", "/videos/sub"));
        await wait(() => expect(searchBar(h.host)).not.toBeNull());
        expect(document.activeElement).toBe(nameField(h.host));
        expect(nameField(h.host)?.value).toBe("");
        await act(async () => el<HTMLElement>(h.host, '[aria-label="Close search"]').click());
        expect(searchBar(h.host)).toBeNull();
        // The open folder has its bar opened too, without moving.
        const length = h.router.history.length;
        await act(async () => searchInFolder((options) => h.router.navigate(options), "photos", "/videos/sub"));
        await wait(() => expect(searchBar(h.host)).not.toBeNull());
        expect(document.activeElement).toBe(nameField(h.host));
        expect(h.router.state.location.href).toBe("/browse/photos/videos/sub");
        expect(h.router.history.length).toBe(length);
    } finally {
        await h.dispose();
    }
});

it("keeps the bar open when the last condition is cleared, and closes it with × clearing the search", async () => {
    const h = await harness("/browse/photos/videos?rating=good&view=clip.mp4");
    try {
        await act(async () => h.router.navigate({ href: "/browse/photos/videos?rating=good" }));
        await wait(() => expect(h.host.querySelector("[data-viewer]")).toBeNull());
        await openCondition(h.host, "Rating");
        const all = [...document.querySelectorAll<HTMLInputElement>('input[type="radio"]')].find(
            (input) => input.parentElement?.textContent === "All",
        )!;
        await act(async () => all.click());
        await wait(() => expect(h.router.state.location.href).toBe("/browse/photos/videos"));
        expect(searchBar(h.host)).not.toBeNull();
        await act(async () => el<HTMLElement>(h.host, '[aria-label="Close search"]').click());
        expect(searchBar(h.host)).toBeNull();
        await act(async () => h.router.navigate({ href: "/browse/photos/videos?q=cat" }));
        await act(async () => el<HTMLElement>(h.host, '[aria-label="Close search"]').click());
        await wait(() => expect(h.router.state.location.href).toBe("/browse/photos/videos"));
        expect(searchBar(h.host)).toBeNull();
        expect(seen.grid?.source).toEqual({ kind: "folder", libraryId: "photos", path: "/videos" });
    } finally {
        await h.dispose();
    }
});

it("closes the bar and clears the search when another folder is opened, and the back operation opens it again from the URL", async () => {
    const h = await harness("/browse/photos/videos?q=cat");
    try {
        expect(searchBar(h.host)).not.toBeNull();
        await act(async () => h.router.navigate({ href: "/browse/photos/videos/sub" }));
        await wait(() => expect(h.router.state.location.pathname).toBe("/browse/photos/videos/sub"));
        expect(searchBar(h.host)).toBeNull();
        expect(seen.grid?.source).toEqual({ kind: "folder", libraryId: "photos", path: "/videos/sub" });
        h.router.history.back();
        await wait(() => expect(h.router.state.location.href).toBe("/browse/photos/videos?q=cat"));
        expect(searchBar(h.host)).not.toBeNull();
        expect(nameField(h.host)?.value).toBe("cat");
    } finally {
        await h.dispose();
    }
});

it("clears the selection when a condition changes", async () => {
    const h = await harness("/browse/photos/videos?q=cat");
    try {
        await act(async () => el<HTMLButtonElement>(h.host, "[data-grid]").click());
        expect(h.host.querySelector("footer")?.textContent).toBe("1");
        await openCondition(h.host, "Tags");
        await act(async () => el<HTMLElement>(document, "#search-tag-sea").click());
        await wait(() => expect(h.router.state.location.href).toBe("/browse/photos/videos?q=cat&tag=sea"));
        expect(h.host.querySelector("footer")?.textContent).toBe("0");
    } finally {
        await h.dispose();
    }
});

it("clears the selection when a condition changes even though the listing stays the folder's", async () => {
    const h = await harness("/browse/photos/videos?q=%20");
    try {
        await act(async () => el(h.host, "[data-grid]").click());
        expect(h.host.querySelector("footer")?.textContent).toBe("1");
        await act(async () => h.router.navigate({ href: "/browse/photos/videos?q=%20&flat=1" }));
        await wait(() => expect(h.host.querySelector("footer")?.textContent).toBe("0"));
        expect(seen.grid?.source).toEqual({ kind: "folder", libraryId: "photos", path: "/videos" });
    } finally {
        await h.dispose();
    }
});

it("opens a folder found by a search in folder view without the search, and an image in the viewer keeping it", async () => {
    const h = await harness("/browse/photos/videos?q=cat");
    try {
        await act(async () =>
            el(h.host, "button[data-grid]").dispatchEvent(new MouseEvent("dblclick", { bubbles: true })),
        );
        await wait(() => expect(h.router.state.location.href).toBe("/browse/photos/videos?view=clip.mp4&q=cat"));
        expect(seen.viewerSource).toMatchObject({ search: { filter: { query: "cat" } } });
        await act(async () => el<HTMLButtonElement>(h.host, "[data-next]").click());
        await wait(() => expect(h.router.state.location.href).toBe("/browse/photos/videos?view=sub%2Fclip.mp4&q=cat"));
        await act(async () => el<HTMLButtonElement>(h.host, "[data-close]").click());
        await wait(() => expect(h.router.state.location.href).toBe("/browse/photos/videos?q=cat"));
    } finally {
        await h.dispose();
    }
});

it("on a narrow screen puts the name field in a row below the header and the other conditions in a sheet that counts them", async () => {
    const h = await harness("/browse/photos/videos?q=cat&rating=good&tag=sea&kind=image&flat=1", true, [], true);
    try {
        const bar = searchBar(h.host)!;
        expect(bar.querySelector('input[aria-label="Search names"]')).not.toBeNull();
        // The rating, the tags, and the kinds are not in the row.
        expect(bar.querySelector('input[type="radio"]')).toBeNull();
        const button = el<HTMLButtonElement>(bar, 'button[aria-label="Conditions (4)"]');
        expect(button.textContent).toBe("4");
        await act(async () => button.click());
        expect(document.querySelector("[role=dialog] input[type=radio]")).not.toBeNull();
        expect(document.querySelector("[role=dialog]")?.textContent).toContain("Do not include subfolders");
        // The tags are a button in the sheet that opens the words in a popover.
        await act(async () => el<HTMLElement>(document, '[role=dialog] button[aria-label="Tags: sea"]').click());
        await act(async () => el<HTMLElement>(document, "#search-tag-trip").click());
        await wait(() => expect(h.router.state.location.search).toMatchObject({ tag: ["sea", "trip"] }));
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
const listingOf = (paths: string[]) =>
    entryPage(
        "photos",
        paths.map((path) => testEntry(path)),
    );
const openArchive = (h: Awaited<ReturnType<typeof harness>>) =>
    act(async () => el(h.host, "[data-grid]").dispatchEvent(new MouseEvent("auxclick", { bubbles: true })));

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
    post.mockReset().mockResolvedValue(listingOf(["/videos/book.zip/002.png"]));
    const h = await harness("/browse/photos/videos", true, [
        { libraryId: "photos", path: "/videos", display: { archiveOpen: "viewer" } },
        { libraryId: "photos", path: "/videos/book.zip", display: { sort: { key: "name", order: "desc" } } },
    ]);
    try {
        await openArchive(h);
        await wait(() => expect(h.router.state.location.href).toBe("/browse/photos/videos/book.zip?view=002.png"));
        expect(post).toHaveBeenCalledWith("/entries", {
            body: {
                scope: { locations: [{ libraryId: "photos", path: "/videos/book.zip" }], recursive: false },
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
    ["has no image or video", () => post.mockResolvedValue(listingOf([]))],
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

const archivesBox = () => el<HTMLElement>(document, "#search-archives");
const flatBox = () => el<HTMLElement>(document, "#search-flat");

it('disables "Also look inside archives" while "Do not include subfolders" is on, keeping its value in the URL for when it is off', async () => {
    const h = await harness("/browse/photos/videos?q=cat&flat=1&archives=1");
    try {
        await openCondition(h.host, "Scope");
        expect(archivesBox().getAttribute("aria-checked")).toBe("false");
        expect(archivesBox().hasAttribute("disabled")).toBe(true);
        expect(seen.grid?.source).toMatchObject({ search: { recursive: false, insideArchives: false } });
        expect(h.router.state.location.href).toContain("archives=1");
        // Turning the subfolders back on restores the choice.
        await act(async () => flatBox().click());
        await wait(() => expect(h.router.state.location.search).not.toHaveProperty("flat"));
        expect(h.router.state.location.href).toContain("archives=1");
        expect(archivesBox().getAttribute("aria-checked")).toBe("true");
        expect(archivesBox().hasAttribute("disabled")).toBe(false);
        expect(seen.grid?.source).toMatchObject({ search: { recursive: true, insideArchives: true } });
        // Chosen in the other order, flat after archives.
        await act(async () => h.router.navigate({ href: "/browse/photos/videos?q=cat" }));
        await act(async () => archivesBox().click());
        await wait(() => expect(h.router.state.location.search).toMatchObject({ archives: "1" }));
        expect(seen.grid?.source).toMatchObject({ search: { recursive: true, insideArchives: true } });
        await act(async () => flatBox().click());
        await wait(() => expect(h.router.state.location.search).toMatchObject({ flat: "1", archives: "1" }));
        expect(archivesBox().getAttribute("aria-checked")).toBe("false");
        expect(seen.grid?.source).toMatchObject({ search: { recursive: false, insideArchives: false } });
    } finally {
        await h.dispose();
    }
});

it("disables the same choice in the sheet of the narrow screen, and does not count flat while the search narrows nothing", async () => {
    const h = await harness("/browse/photos/videos?flat=1&archives=1", true, [], true);
    try {
        const bar = el(h.host, "section[aria-label=Search]");
        const button = el<HTMLButtonElement>(bar, 'button[aria-label="Conditions (0)"]');
        expect(button.textContent).toBe("");
        await act(async () => button.click());
        expect(archivesBox().getAttribute("aria-checked")).toBe("false");
        expect(archivesBox().hasAttribute("disabled")).toBe(true);
        expect(flatBox().getAttribute("aria-checked")).toBe("true");
    } finally {
        await h.dispose();
    }
});

it("counts flat on the narrow screen once a name term, a rating, or a tag narrows the search", async () => {
    for (const [query, count] of [
        ["flat=1", "0"],
        ["flat=1&q=cat", "1"],
        ["flat=1&rating=good", "2"],
        ["flat=1&tag=sea", "2"],
    ] as const) {
        const h = await harness(`/browse/photos/videos?${query}`, true, [], true);
        try {
            expect(
                el<HTMLButtonElement>(el(h.host, "section[aria-label=Search]"), 'button[aria-label^="Conditions"]')
                    .textContent,
            ).toBe(count === "0" ? "" : count);
        } finally {
            await h.dispose();
        }
    }
});

it("does not open the bar again on back or forward, after a move that never happened, or for a request that a later one replaced", async () => {
    const h = await harness("/browse/photos/videos");
    try {
        await act(async () => searchInFolder((options) => h.router.navigate(options), "photos", "/videos/sub"));
        await wait(() => expect(searchBar(h.host)).not.toBeNull());
        await act(async () => el<HTMLElement>(h.host, '[aria-label="Close search"]').click());
        expect(searchBar(h.host)).toBeNull();
        await act(async () => h.router.navigate({ href: "/browse/photos/other" }));
        await wait(() => expect(h.router.state.location.pathname).toBe("/browse/photos/other"));
        // Back to the entry whose token was used, and forward again.
        await act(async () => h.router.history.back());
        await wait(() => expect(h.router.state.location.pathname).toBe("/browse/photos/videos/sub"));
        expect(searchBar(h.host)).toBeNull();
        await act(async () => h.router.history.forward());
        await wait(() => expect(h.router.state.location.pathname).toBe("/browse/photos/other"));
        expect(searchBar(h.host)).toBeNull();
        // A request whose move never happened opens nothing on a later visit to its folder.
        searchInFolder(() => undefined, "photos", "/videos/sub");
        await act(async () => h.router.navigate({ href: "/browse/photos/videos/sub" }));
        await wait(() => expect(h.router.state.location.pathname).toBe("/browse/photos/videos/sub"));
        expect(searchBar(h.host)).toBeNull();
        await act(async () => h.router.navigate({ href: "/browse/photos/other" }));
        await wait(() => expect(h.router.state.location.pathname).toBe("/browse/photos/other"));
        // Such a request is dropped by the next one, so its token opens nothing.
        let stale: { href: string; state?: { searchBar: string } } | undefined;
        searchInFolder((options) => (stale = options), "photos", "/videos/sub");
        await act(async () => searchInFolder((options) => h.router.navigate(options), "photos", "/videos"));
        await wait(() => expect(searchBar(h.host)).not.toBeNull());
        await act(async () => el<HTMLElement>(h.host, '[aria-label="Close search"]').click());
        await act(async () => h.router.navigate({ href: stale?.href ?? "/", state: stale?.state ?? {} }));
        await wait(() => expect(h.router.state.location.pathname).toBe("/browse/photos/videos/sub"));
        expect(searchBar(h.host)).toBeNull();
    } finally {
        await h.dispose();
    }
});
