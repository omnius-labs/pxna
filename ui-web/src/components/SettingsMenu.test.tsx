// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import {
    type FolderSetting,
    folderSettingsQuery,
    UNREAD_FOLDER_SETTINGS,
    useFolderDisplay,
} from "../library/folderSettings";
import { DEFAULT_PREFERENCES, preferencesQuery } from "../library/preferences";
import { seedFolderSettings, seedPreferences, stubMatchMedia, stubResizeObserver } from "../testing/preferences";
import { folderViewMenuValues, SettingsMenu } from "./SettingsMenu";

const mocks = vi.hoisted(() => ({ get: vi.fn(), put: vi.fn(), delete: vi.fn() }));

vi.mock("../api/client", async (importOriginal) => ({
    ...(await importOriginal<typeof import("../api/client")>()),
    api: { GET: mocks.get, PUT: mocks.put, DELETE: mocks.delete },
}));

let host: HTMLDivElement;
let root: Root;
let client: QueryClient;
let restore: () => void = () => {};
let restoreObserver: () => void = () => {};

beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    mocks.put.mockReset();
    mocks.put.mockImplementation(
        async (path: string, options: { body: { display?: unknown }; params?: { query: { path: string } } }) => ({
            data:
                path === "/preferences"
                    ? options.body
                    : { libraryId: "p", path: options.params?.query.path, display: options.body.display },
            response: { ok: true },
        }),
    );
    mocks.delete.mockReset();
    mocks.delete.mockResolvedValue({ response: { ok: true, status: 204 } });
    mocks.get.mockReset();
    mocks.get.mockResolvedValue({
        data: { version: "v0.1.0", distribution: "docker", checkEnabled: true },
        response: { ok: true },
    });
    restoreObserver = stubResizeObserver();
    client = new QueryClient();
    seedPreferences(client);
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
});

afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    client.clear();
    restore();
    restoreObserver();
});

async function open(narrow: boolean) {
    restore = stubMatchMedia(narrow);
    await act(async () =>
        root.render(
            <QueryClientProvider client={client}>
                <SettingsMenu />
            </QueryClientProvider>,
        ),
    );
    await act(async () => document.querySelector<HTMLButtonElement>('button[aria-label="Settings"]')!.click());
}

const cached = () => client.getQueryData(preferencesQuery.queryKey)!;
const item = (group: string, label: string) => {
    const element = [...document.querySelectorAll<HTMLButtonElement>(`[aria-label="${group}"] button`)].find(
        (button) => button.textContent === label,
    );
    if (!element) throw new Error(`${group} の ${label} の選択がない`);
    return element;
};
const settle = async (check: () => void) =>
    vi.waitFor(async () => {
        await act(async () => {
            await Promise.resolve();
        });
        check();
    });

it.each([false, true])("changes only the active set and hides grid size controls (narrow=%s)", async (narrow) => {
    await open(narrow);
    // 一覧の表示、タイルサイズ、サムネイルの形、並べ替えを 1 つのポップオーバーに出す。元の画像への差し替えは、ビューアの設定にある。
    expect(document.querySelector('[aria-label="List view"]')).not.toBeNull();
    expect(document.querySelector('[role="slider"]')).not.toBeNull();
    expect(document.querySelector('[aria-label="Thumbnail shape"]')).not.toBeNull();
    expect(document.querySelector('[aria-label="Switch to the original image"]')).toBeNull();
    expect(document.querySelector('[aria-label="Sort key"]')).not.toBeNull();
    expect(document.querySelector('[aria-label="Sort order"]')).not.toBeNull();
    await act(async () => item("List view", "List").click());
    const preferences = cached();
    expect(narrow ? preferences.narrow.view : preferences.wide.view).toBe("list");
    expect(narrow ? preferences.wide : preferences.narrow).toEqual(
        narrow ? DEFAULT_PREFERENCES.wide : DEFAULT_PREFERENCES.narrow,
    );
    await settle(() => expect(document.querySelector('[role="slider"]')).toBeNull());
    await act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "+" }));
        window.dispatchEvent(new WheelEvent("wheel", { ctrlKey: true, deltaY: -100 }));
    });
    expect(cached().wide.tileSize).toBe(DEFAULT_PREFERENCES.wide.tileSize);
});

it.each([false, true])(
    "一覧の設定に、ビューアだけの設定（元の画像への差し替えとフィルムストリップ）を出さない (narrow=%s)",
    async (narrow) => {
        await open(narrow);
        expect(document.querySelector('[aria-label="Switch to the original image"]')).toBeNull();
        expect(document.querySelector('[aria-label="Filmstrip size"]')).toBeNull();
        expect(document.body.textContent).not.toContain("Switch to the original image");
    },
);

it("並べ替えの向きを変えると、組によらない sort だけが変わる", async () => {
    await open(false);
    await act(async () => item("Sort order", "Descending").click());
    expect(cached().sort).toEqual({ ...DEFAULT_PREFERENCES.sort, order: "desc" });
    expect(cached().wide).toEqual(DEFAULT_PREFERENCES.wide);
    expect(cached().narrow).toEqual(DEFAULT_PREFERENCES.narrow);
});

it("writes the whole preferences once after the edits stop", async () => {
    await open(false);
    await act(async () => item("Thumbnail shape", "Fit").click());
    await act(async () => item("List view", "List").click());
    expect(mocks.put).not.toHaveBeenCalled();

    await vi.waitFor(
        async () => {
            await act(async () => {
                await Promise.resolve();
            });
            expect(mocks.put).toHaveBeenCalledTimes(1);
        },
        { timeout: 3000 },
    );
    expect(mocks.put.mock.calls[0]?.[1]?.body).toEqual({
        ...DEFAULT_PREFERENCES,
        wide: { ...DEFAULT_PREFERENCES.wide, thumbnailShape: "fit", view: "list" },
    });
});

it("offers the grid and the list only, and no Layout choice and no sort in a timeline Shelf", async () => {
    restore = stubMatchMedia(false);
    const onSet = vi.fn();
    const menu = (view: "grid" | "timeline") =>
        act(async () =>
            root.render(
                <QueryClientProvider client={client}>
                    <SettingsMenu
                        values={{
                            set: { view, tileSize: 3, thumbnailShape: "crop" },
                            sort: { key: "name", order: "asc" },
                            onSet,
                            onSort: vi.fn(),
                            archiveOpen: "folder",
                            onArchiveOpen: vi.fn(),
                        }}
                    />
                </QueryClientProvider>,
            ),
        );
    const openMenu = () =>
        act(async () => document.querySelector<HTMLButtonElement>('button[aria-label="Settings"]')!.click());
    await menu("grid");
    await openMenu();
    expect(() => item("List view", "Timeline")).toThrow();
    await act(async () => item("List view", "List").click());
    expect(onSet).toHaveBeenLastCalledWith({ view: "list" });
    await act(async () => root.render(null));
    await menu("timeline");
    await openMenu();
    expect(document.querySelector('[aria-label="List view"]')).toBeNull();
    expect(document.querySelector('[aria-label="Sort key"]')).toBeNull();
    expect(document.querySelector('[role="slider"]')).not.toBeNull();
});

it("offers no timeline Layout in folder view", async () => {
    await open(false);
    expect(() => item("List view", "Timeline")).toThrow();
});

it("言語を選ぶとブラウザに保存し、画面の言語を切り替える", async () => {
    Element.prototype.scrollIntoView = () => {};
    await open(false);
    expect(document.querySelector('button[aria-label="Language"]')?.textContent).toBe("Auto");
    await act(async () => document.querySelector<HTMLButtonElement>('button[aria-label="Language"]')!.click());
    const option = [...document.querySelectorAll<HTMLElement>('[role="option"]')].find(
        (o) => o.textContent === "日本語",
    );
    await act(async () => option!.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
    expect(window.localStorage.getItem("pxna.language")).toBe("ja");
    expect(document.documentElement.lang).toBe("ja");
});

it("今の表示と同じ言語に解決される選択でも、選んだ項目を表示し、保存する", async () => {
    Element.prototype.scrollIntoView = () => {};
    await open(false);
    const trigger = () => document.querySelector('button[aria-label="Language"]');
    const choose = async (name: string) => {
        await act(async () => (trigger() as HTMLButtonElement).click());
        const option = [...document.querySelectorAll<HTMLElement>('[role="option"]')].find(
            (o) => o.textContent === name,
        );
        await act(async () => option!.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
    };
    // ブラウザの言語が英語なので、English を選んでも画面の言語は変わらない。
    await choose("English");
    expect(trigger()?.textContent).toBe("English");
    expect(window.localStorage.getItem("pxna.language")).toBe("en");
    await choose("Auto");
    expect(trigger()?.textContent).toBe("Auto");
    expect(window.localStorage.getItem("pxna.language")).toBeNull();
});

it("shows a screen's own values and sends their changes to its handlers instead of the display preferences", async () => {
    restore = stubMatchMedia(false);
    const onSet = vi.fn();
    const onSort = vi.fn();
    const onArchiveOpen = vi.fn();
    await act(async () =>
        root.render(
            <QueryClientProvider client={client}>
                <SettingsMenu
                    values={{
                        set: { view: "grid", tileSize: 5, thumbnailShape: "fit" },
                        sort: { key: "size", order: "desc" },
                        onSet,
                        onSort,
                        archiveOpen: "folder",
                        onArchiveOpen,
                    }}
                />
            </QueryClientProvider>,
        ),
    );
    await act(async () => document.querySelector<HTMLButtonElement>('button[aria-label="Settings"]')!.click());
    expect(document.querySelector('[role="slider"]')?.getAttribute("aria-valuenow")).toBe("5");
    expect(item("Thumbnail shape", "Fit").getAttribute("data-state")).toBe("on");
    await act(async () => item("List view", "List").click());
    expect(onSet).toHaveBeenLastCalledWith({ view: "list" });
    await act(async () => item("Sort order", "Ascending").click());
    expect(onSort).toHaveBeenLastCalledWith({ order: "asc" });
    await act(async () => item("Open archives", "In viewer").click());
    expect(onArchiveOpen).toHaveBeenLastCalledWith("viewer");
    await new Promise((done) => setTimeout(done, 600));
    expect(mocks.put).not.toHaveBeenCalled();
    expect(cached()).toEqual(DEFAULT_PREFERENCES);
});

it("changes how an archive opens in the display preferences without a screen's values", async () => {
    await open(false);
    expect(item("Open archives", "As folder").getAttribute("data-state")).toBe("on");
    await act(async () => item("Open archives", "In viewer").click());
    expect(cached().archiveOpen).toBe("viewer");
});

/// Folder view of `path` in the Library `p`, as the folder view screen gives the menu its values.
function FolderView({ path }: { path: string }) {
    const display = useFolderDisplay("p", path);
    return <SettingsMenu values={folderViewMenuValues(display, (folder) => `Photos${folder}`)} />;
}

async function openFolder(path: string, settings: FolderSetting[] = []) {
    restore = stubMatchMedia(false);
    client.clear();
    seedFolderSettings(client, settings);
    seedPreferences(client);
    await renderFolder(path);
    await act(async () => document.querySelector<HTMLButtonElement>('button[aria-label="Settings"]')!.click());
}
const renderFolder = (path: string) =>
    act(async () =>
        root.render(
            <QueryClientProvider client={client}>
                <FolderView path={path} />
            </QueryClientProvider>,
        ),
    );
const switchElement = () => document.querySelector<HTMLButtonElement>('[role="switch"]');
const resetButton = () =>
    [...document.querySelectorAll<HTMLButtonElement>("button")].find((button) => button.textContent === "Reset");
const folderSettings = () => client.getQueryData(folderSettingsQuery.queryKey)!;
const folderSources = () => [...document.querySelectorAll("[data-folder-source]")].map((note) => note.textContent);

it("starts the switch on in a folder with its own settings, and decides it again in another folder", async () => {
    await openFolder("/a", [{ libraryId: "p", path: "/a", display: { wide: { view: "list" } } }]);
    expect(switchElement()?.getAttribute("aria-checked")).toBe("true");
    expect(resetButton()).toBeDefined();
    expect(item("List view", "List").getAttribute("data-state")).toBe("on");
    expect(item("List view", "Grid").disabled).toBe(false);
    await renderFolder("/a/b");
    expect(switchElement()?.getAttribute("aria-checked")).toBe("false");
    expect(resetButton()).toBeUndefined();
    // The subfolder takes the Layout from /a, so it is named, and it cannot be changed while the switch is off.
    expect(folderSources()).toEqual(["Set by Photos/a"]);
    expect(item("List view", "Grid").disabled).toBe(true);
    await act(async () => switchElement()!.click());
    expect(item("List view", "Grid").disabled).toBe(false);
    expect(folderSources()).toEqual(["Set by Photos/a"]);
});

it("saves only the changed value in the folder's settings while the switch is on", async () => {
    await openFolder("/a", [{ libraryId: "p", path: "/a", display: { wide: { view: "list" } } }]);
    await act(async () => item("Thumbnail shape", "Fit").click());
    await act(async () => item("Open archives", "In viewer").click());
    expect(folderSettings().settings).toEqual([
        {
            libraryId: "p",
            path: "/a",
            display: { wide: { view: "list", thumbnailShape: "fit" }, archiveOpen: "viewer" },
        },
    ]);
    await vi.waitFor(() => expect(mocks.put).toHaveBeenCalledTimes(1), { timeout: 3000 });
    expect(mocks.put).toHaveBeenCalledWith("/libraries/{libraryId}/entries/folder-settings", {
        params: { path: { libraryId: "p" }, query: { path: "/a" } },
        body: { display: { wide: { view: "list", thumbnailShape: "fit" }, archiveOpen: "viewer" } },
        keepalive: true,
    });
    expect(cached()).toEqual(DEFAULT_PREFERENCES);
});

it("sends changes to the display preferences while the switch is off, but not a value that a folder sets", async () => {
    await openFolder("/a/b", [{ libraryId: "p", path: "/a", display: { wide: { tileSize: 5 } } }]);
    expect(document.querySelector('[role="slider"]')?.getAttribute("aria-valuenow")).toBe("5");
    expect(document.querySelector('[role="slider"]')?.closest("[data-disabled]")).not.toBeNull();
    await act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "+" }));
        window.dispatchEvent(new WheelEvent("wheel", { ctrlKey: true, deltaY: -100 }));
    });
    await act(async () => item("Thumbnail shape", "Fit").click());
    expect(cached().wide).toEqual({ ...DEFAULT_PREFERENCES.wide, thumbnailShape: "fit" });
    expect(folderSettings().settings).toEqual([{ libraryId: "p", path: "/a", display: { wide: { tileSize: 5 } } }]);
});

it("removes the folder's settings with Reset and turns the switch off", async () => {
    await openFolder("/a", [{ libraryId: "p", path: "/a", display: { archiveOpen: "viewer" } }]);
    await act(async () => resetButton()!.click());
    expect(mocks.delete).toHaveBeenCalledWith("/libraries/{libraryId}/entries/folder-settings", {
        params: { path: { libraryId: "p" }, query: { path: "/a" } },
    });
    expect(folderSettings().settings).toEqual([]);
    expect(switchElement()?.getAttribute("aria-checked")).toBe("false");
    expect(resetButton()).toBeUndefined();
});

it("offers no switch while the folder settings are unread, and sends the changes to the display preferences", async () => {
    restore = stubMatchMedia(false);
    client.setQueryData(folderSettingsQuery.queryKey, UNREAD_FOLDER_SETTINGS);
    await renderFolder("/a");
    await act(async () => document.querySelector<HTMLButtonElement>('button[aria-label="Settings"]')!.click());
    expect(switchElement()).toBeNull();
    await act(async () => item("Open archives", "In viewer").click());
    expect(cached().archiveOpen).toBe("viewer");
    expect(folderSettings()).toEqual(UNREAD_FOLDER_SETTINGS);
});

it("selects no way of opening archives while a Shelf leaves it unset, and either choice sets it", async () => {
    restore = stubMatchMedia(false);
    const onArchiveOpen = vi.fn();
    await act(async () =>
        root.render(
            <QueryClientProvider client={client}>
                <SettingsMenu
                    values={{
                        set: { view: "grid", tileSize: 3, thumbnailShape: "crop" },
                        sort: { key: "name", order: "asc" },
                        onSet: vi.fn(),
                        onSort: vi.fn(),
                        archiveOpen: undefined,
                        onArchiveOpen,
                    }}
                />
            </QueryClientProvider>,
        ),
    );
    await act(async () => document.querySelector<HTMLButtonElement>('button[aria-label="Settings"]')!.click());
    expect(item("Open archives", "As folder").getAttribute("data-state")).toBe("off");
    expect(item("Open archives", "In viewer").getAttribute("data-state")).toBe("off");
    await act(async () => item("Open archives", "As folder").click());
    expect(onArchiveOpen).toHaveBeenLastCalledWith("folder");
});

/// `GET /version` の応答で、新しいリリースと、それを適用する手順を出す。
const versionAnswer = (distribution: "docker" | "windows" | "source", latest?: { version: string; url: string }) => ({
    data: { version: "v0.1.0", distribution, checkEnabled: true, ...(latest === undefined ? {} : { latest }) },
    response: { ok: true },
});

const settleVersion = async () =>
    vi.waitFor(async () => {
        await act(async () => {
            await Promise.resolve();
        });
        if (client.getQueryData(["version"]) === undefined) throw new Error("version is not read");
    });

it.each([
    ["docker", "Run ./pxna.sh update on the host to apply it."],
    ["windows", "Choose to update from the tray to apply it."],
    ["source", "Pull the source and build again to apply it."],
] as const)("shows the newer release with the step of %s", async (distribution, step) => {
    mocks.get.mockResolvedValue(
        versionAnswer(distribution, { version: "0.2.0", url: "https://example.test/releases/v0.2.0" }),
    );
    await open(false);
    await settleVersion();
    expect(document.body.textContent).toContain("Pxna 0.2.0 is available");
    expect(document.body.textContent).toContain(step);
    expect(document.querySelector('a[href="https://example.test/releases/v0.2.0"]')).not.toBeNull();
    expect(document.querySelector("[data-update-mark]")).not.toBeNull();
});

it("shows no notice and no mark when no release is newer", async () => {
    await open(false);
    await settleVersion();
    expect(document.body.textContent).not.toContain("is available");
    expect(document.querySelector("[data-update-mark]")).toBeNull();
});
