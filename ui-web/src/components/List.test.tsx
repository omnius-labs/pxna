// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ImageWants } from "../images/wants";
import { type Entry, entryPlace, type FolderListing } from "../library/entries";
import type { ListingSource } from "../library/listing";
import type { SortPreference } from "../library/preferences";
import { emptySelection } from "../library/selection";
import { CROSS_LIBRARY_SCOPE, entryAddress } from "../location";
import { entryPage } from "../testing/entryPages";
import { stubResizeObserver } from "../testing/preferences";
import { List } from "./List";

// `post` answers `POST /entries`; a folder asks for the capabilities first.
const { post } = vi.hoisted(() => ({ post: vi.fn() }));
vi.mock("../api/client", async (original) => {
    const { FULL_LISTING_CAPABILITIES } = await import("../testing/entryPages");
    return {
        ...(await original<typeof import("../api/client")>()),
        api: { POST: post, GET: async () => FULL_LISTING_CAPABILITIES },
    };
});
vi.mock("@tanstack/react-virtual", () => ({
    useVirtualizer: (options: { count: number; estimateSize: () => number }) => ({
        range: { startIndex: 0, endIndex: 1 },
        scrollDirection: null,
        measure: () => {},
        scrollToIndex: () => {},
        getTotalSize: () => options.count * options.estimateSize(),
        getVirtualItems: () =>
            [0, 1].map((index) => ({
                index,
                key: index,
                start: index * options.estimateSize(),
                size: options.estimateSize(),
            })),
    }),
}));

// The wide list watches the widths of its headings.
let restoreObserver: () => void = () => {};
beforeEach(() => {
    restoreObserver = stubResizeObserver();
});
afterEach(() => {
    restoreObserver();
    vi.restoreAllMocks();
});

const listPage = (): FolderListing => ({
    entries: [0, 1].map((i) => ({
        name: `f${i}.txt`,
        path: i === 0 ? "/base/f0.txt" : "/base/deep/f1.txt",
        kind: "file",
        metadata: { size: 123, readonly: false, modifiedAt: "2026-10-05T01:02:03Z" },
    })),
    totalCount: 2500,
    offset: 0,
    snapshot: "one",
    truncated: false,
});
const searchSource = (recursive: boolean, query = "txt"): ListingSource => ({
    kind: "shelf",
    scope: { locations: [{ libraryId: "search", path: "/base" }], recursive },
    filter: { query },
});
const placeUnder = (entry: Entry) =>
    entryPlace("/base", { ...entry, path: entryAddress(CROSS_LIBRARY_SCOPE, entry.path).path });
const searchLocation = { libraryId: "search", path: "/base" };
const answer = (page: FolderListing, libraryId = "big") =>
    entryPage(libraryId, page.entries, {
        offset: page.offset,
        totalCount: page.totalCount,
        snapshot: page.snapshot,
        warnings: {
            cutOffLocations: page.truncated ? [searchLocation] : [],
            walkedLocations: page.indexed === false ? [searchLocation] : [],
        },
    });
/// 検索の応答。Entry は Library の id を添える。
const searchPage = (page: FolderListing) => answer(page, "search");
const folderSource: ListingSource = { kind: "folder", libraryId: "big", path: "/" };
async function harness(
    narrow: boolean,
    source: ListingSource = folderSource,
    data: ReturnType<typeof answer> | null = answer(listPage()),
    place?: (entry: Entry) => string,
    expectIndex = false,
) {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    post.mockImplementation(() => (data === null ? new Promise(() => {}) : Promise.resolve(data)));
    const client = new QueryClient();
    const host = document.createElement("div");
    const actualRoot = createRoot(host);
    const onSort = vi.fn();
    const render = async (sort: SortPreference = { key: "name", order: "asc" }) => {
        await act(async () =>
            actualRoot.render(
                <QueryClientProvider client={client}>
                    <List
                        source={source}
                        place={place}
                        expectIndex={expectIndex}
                        shape="crop"
                        narrow={narrow}
                        sort={sort}
                        onSort={onSort}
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
    await render();
    if (data)
        await vi.waitFor(async () => {
            await act(async () => {
                await Promise.resolve();
            });
            expect(host.querySelector("[data-view=list]")).not.toBeNull();
        });
    return {
        host,
        render,
        onSort,
        dispose: async () => {
            await act(async () => {
                actualRoot.unmount();
            });
            client.clear();
            post.mockReset();
        },
    };
}
it("renders five wide columns and sorts through their headings", async () => {
    const h = await harness(false);
    try {
        expect(h.host.querySelectorAll("[role=columnheader]")).toHaveLength(5);
        expect(h.host.querySelector("[role=option]")!.children).toHaveLength(5);
        expect((h.host.querySelector("[role=listbox] > div") as HTMLElement).style.height).toBe("140000px");
        const modified = [...h.host.querySelectorAll("button")].find((button) =>
            button.textContent?.startsWith("Modified"),
        )!;
        await act(async () => modified.click());
        expect(h.onSort).toHaveBeenLastCalledWith({ key: "modified_at", order: "asc" });
        await h.render({ key: "modified_at", order: "asc" });
        await vi.waitFor(async () => {
            await act(async () => {
                await Promise.resolve();
            });
            expect(h.host.querySelector('[role="columnheader"][aria-sort="ascending"]')?.textContent).toContain(
                "Modified",
            );
        });
        const currentModified = [...h.host.querySelectorAll("button")].find((button) =>
            button.textContent?.startsWith("Modified"),
        )!;
        await act(async () => currentModified.click());
        expect(h.onSort).toHaveBeenLastCalledWith({ key: "modified_at", order: "desc" });
    } finally {
        await h.dispose();
    }
});
it("広いリストの見出しは列ごとに幅のつまみを持ち、ドラッグと矢印キーで幅を変えて端末に保存し、ダブルクリックで初期値に戻す", async () => {
    window.localStorage.clear();
    const h = await harness(false, searchSource(true), searchPage(listPage()), placeUnder);
    try {
        const handle = (label: string) => {
            const found = h.host.querySelector<HTMLElement>(`[role=separator][aria-label="${label} column width"]`);
            if (found === null) throw new Error(`No handle for ${label}`);
            return found;
        };
        const template = () => ({
            header: h.host.querySelector<HTMLElement>("[role=row]")?.style.gridTemplateColumns,
            row: h.host.querySelector<HTMLElement>("[role=option]")?.style.gridTemplateColumns,
        });
        expect([...h.host.querySelectorAll("[role=columnheader] [role=separator]")].map((el) => el.ariaLabel)).toEqual([
            "Name column width",
            "Place column width",
            "Modified column width",
            "Size column width",
            "Type column width",
        ]);
        expect(template()).toEqual({
            header: "48px minmax(0px, 360px) minmax(0px, 240px) 150px 84px 80px",
            row: "48px minmax(0px, 360px) minmax(0px, 240px) 150px 84px 80px",
        });
        // jsdom does not lay out, so the drag starts from the saved width.
        const name = handle("Name");
        await act(async () => {
            name.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true, clientX: 500 }));
            name.dispatchEvent(new MouseEvent("pointermove", { bubbles: true, clientX: 400 }));
            name.dispatchEvent(new MouseEvent("pointerup", { bubbles: true, clientX: 400 }));
        });
        expect(template().row).toBe("48px minmax(0px, 260px) minmax(0px, 240px) 150px 84px 80px");
        expect(JSON.parse(window.localStorage.getItem("pxna.listColumns") ?? "{}")).toMatchObject({ name: 260 });
        await act(async () => {
            handle("Size").dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, key: "ArrowRight" }));
        });
        expect(template().header).toBe("48px minmax(0px, 260px) minmax(0px, 240px) 150px 100px 80px");
        await act(async () => {
            name.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
        });
        expect(template().header).toBe("48px minmax(0px, 360px) minmax(0px, 240px) 150px 100px 80px");
        expect(JSON.parse(window.localStorage.getItem("pxna.listColumns") ?? "{}")).toMatchObject({
            name: 360,
            size: 100,
        });
    } finally {
        await h.dispose();
        window.localStorage.clear();
    }
});
// Lays the headings out at the given widths, as jsdom does not lay out.
const layOut = (widths: Partial<Record<string, number>>) =>
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
        const width = widths[this.dataset.column ?? ""] ?? 0;
        return { width, height: 0, x: 0, y: 0, top: 0, left: 0, right: width, bottom: 0, toJSON: () => ({}) };
    });
const savedColumns = () => JSON.parse(window.localStorage.getItem("pxna.listColumns") ?? "{}");
const openColumnMenu = async (host: HTMLElement, label: string) => {
    const heading = [...host.querySelectorAll<HTMLElement>("[role=columnheader]")].find((cell) =>
        cell.querySelector(`[aria-label="${label} column width"]`),
    );
    await act(async () => heading?.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, button: 2 })));
    return [...document.querySelectorAll<HTMLElement>('[role="menu"] [role="menuitem"]')];
};
const chooseColumnMenu = async (host: HTMLElement, label: string, item: string) => {
    const items = await openColumnMenu(host, label);
    await act(async () => items.find((candidate) => candidate.textContent === item)?.click());
};
it("最小幅より縮んだ列のつまみは表示中の幅を値と最小に持ち、広げても保存した幅を減らさず、狭めない", async () => {
    window.localStorage.clear();
    // The name and the location are laid out at 77 px, below the name's minimum of 120 px, as in a narrow listing.
    layOut({ name: 77, place: 77, modified_at: 150, size: 84, kind: 80 });
    const h = await harness(false, searchSource(true), searchPage(listPage()), placeUnder);
    try {
        const name = h.host.querySelector<HTMLElement>('[role=separator][aria-label="Name column width"]');
        expect([name?.ariaValueNow, name?.ariaValueMin, name?.ariaValueMax]).toEqual(["77", "77", "1200"]);
        // The listing has no room for more, so the saved 360 px stays.
        await act(async () => {
            name?.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true, clientX: 500 }));
            name?.dispatchEvent(new MouseEvent("pointermove", { bubbles: true, clientX: 600 }));
            name?.dispatchEvent(new MouseEvent("pointerup", { bubbles: true, clientX: 600 }));
        });
        expect(savedColumns()).toMatchObject({ name: 360 });
        for (const key of ["ArrowRight", "ArrowLeft"]) {
            await act(async () => {
                name?.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, key }));
            });
            expect(savedColumns()).toMatchObject({ name: 360 });
        }
        expect(name?.ariaValueNow).toBe("77");
        const items = await openColumnMenu(h.host, "Name");
        expect(items.map((item) => [item.textContent, item.ariaDisabled === "true"])).toEqual([
            ["Widen", true],
            ["Narrow", true],
            ["Reset width", false],
        ]);
    } finally {
        await h.dispose();
        window.localStorage.clear();
    }
});
it("保存した幅より縮んだ列は、表示中の幅から狭める", async () => {
    window.localStorage.clear();
    layOut({ name: 300, place: 200, modified_at: 150, size: 84, kind: 80 });
    const h = await harness(false, searchSource(true), searchPage(listPage()), placeUnder);
    try {
        const name = h.host.querySelector<HTMLElement>('[role=separator][aria-label="Name column width"]');
        expect([name?.ariaValueNow, name?.ariaValueMin]).toEqual(["300", "120"]);
        await act(async () => {
            name?.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, key: "ArrowLeft" }));
        });
        expect(savedColumns()).toMatchObject({ name: 284 });
    } finally {
        await h.dispose();
        window.localStorage.clear();
    }
});
it("列の見出しのコンテキストメニューは、ドラッグせずに幅を広げ、狭め、初期値に戻す", async () => {
    window.localStorage.clear();
    const h = await harness(false, searchSource(true), searchPage(listPage()), placeUnder);
    try {
        const template = () => h.host.querySelector<HTMLElement>("[role=row]")?.style.gridTemplateColumns;
        expect((await openColumnMenu(h.host, "Name")).map((item) => item.textContent)).toEqual([
            "Widen",
            "Narrow",
            "Reset width",
        ]);
        await act(async () => document.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, key: "Escape" })));
        await chooseColumnMenu(h.host, "Name", "Narrow");
        expect(template()).toBe("48px minmax(0px, 320px) minmax(0px, 240px) 150px 84px 80px");
        expect(savedColumns()).toMatchObject({ name: 320 });
        await chooseColumnMenu(h.host, "Place", "Widen");
        expect(savedColumns()).toMatchObject({ name: 320, place: 280 });
        await chooseColumnMenu(h.host, "Name", "Reset width");
        expect(template()).toBe("48px minmax(0px, 360px) minmax(0px, 280px) 150px 84px 80px");
        expect(savedColumns()).toMatchObject({ name: 360, place: 280 });
    } finally {
        await h.dispose();
        window.localStorage.clear();
    }
});
it("renders two lines without headings on a narrow screen", async () => {
    const h = await harness(true);
    try {
        expect(h.host.querySelectorAll("[role=columnheader]")).toHaveLength(0);
        const lines = h.host.querySelector("[data-two-lines]")!;
        expect(lines.children).toHaveLength(2);
        expect(lines.children[0]!.textContent).toBe("f0.txt");
        expect(lines.children[1]!.textContent).toContain(" · 123 B");
    } finally {
        await h.dispose();
    }
});

it("広いリストは名前の次に、並べ替えない場所の列を足す", async () => {
    const h = await harness(false, searchSource(true), searchPage(listPage()), placeUnder);
    try {
        expect(h.host.querySelectorAll("[role=columnheader]")).toHaveLength(6);
        const heading = [...h.host.querySelectorAll("[role=columnheader]")].find((el) => el.textContent === "Place")!;
        expect(heading.querySelector("button")).toBeNull();
        const rows = [...h.host.querySelectorAll("[role=option]")];
        expect(rows[0]!.children[2]!.textContent).toBe(".");
        expect(rows[1]!.children[2]!.textContent).toBe("deep");
    } finally {
        await h.dispose();
    }
});
it("狭いリストは配下の検索の場所を 2 段目の頭に置く", async () => {
    const h = await harness(true, searchSource(true), searchPage(listPage()), placeUnder);
    try {
        const lines = [...h.host.querySelectorAll("[data-two-lines]")];
        expect(lines[0]!.children[1]!.textContent).toMatch(/^\. · /);
        expect(lines[1]!.children[1]!.textContent).toMatch(/^deep · /);
        expect(h.host.querySelectorAll("[role=columnheader]")).toHaveLength(0);
    } finally {
        await h.dispose();
    }
});
it("直下の絞り込みでは場所を出さない", async () => {
    const h = await harness(false, searchSource(false), searchPage(listPage()));
    try {
        expect(h.host.querySelectorAll("[role=columnheader]")).toHaveLength(5);
        expect(h.host.querySelector("[title=deep]")).toBeNull();
    } finally {
        await h.dispose();
    }
});
it.each([true, false])("リストは配下の最初のページだけ検索中と示す %s", async (recursive) => {
    const h = await harness(false, searchSource(recursive), null, recursive ? placeUnder : undefined);
    try {
        expect(h.host.textContent).toBe(recursive ? "Searching…" : "Loading…");
    } finally {
        await h.dispose();
    }
});
it.each([false, true])("リストは検索の 0 件と打ち切りを示す %s", async (truncated) => {
    const h = await harness(
        false,
        searchSource(true, "missing"),
        searchPage({ entries: [], totalCount: 0, offset: 0, snapshot: "empty", truncated }),
        placeUnder,
    );
    try {
        expect(h.host.textContent).toContain("No matching items.");
        expect(h.host.querySelector('[role="status"]')?.textContent).toBe(
            truncated ? "Showing part of the results. Move the locations deeper and search again." : undefined,
        );
    } finally {
        await h.dispose();
    }
});
it("リストは結果があるときも打ち切りを示す", async () => {
    const h = await harness(false, searchSource(true), searchPage({ ...listPage(), truncated: true }), placeUnder);
    try {
        expect(h.host.querySelector('[role="status"]')?.textContent).toContain("Move the locations deeper");
    } finally {
        await h.dispose();
    }
});
it.each([
    ["the index did not answer a search it should", true, false, true],
    ["the index answered", true, true, false],
    ["the search is one that walks by design", false, false, false],
])("the list shows the index notice only when %s", async (_, expectIndex, indexed, shown) => {
    const h = await harness(false, searchSource(true), searchPage({ ...listPage(), indexed }), placeUnder, expectIndex);
    try {
        const notice = "The index is being built, so the results may be incomplete.";
        expect(h.host.textContent?.includes(notice)).toBe(shown);
    } finally {
        await h.dispose();
    }
});
it("リストは 0 件の通常の一覧を空のフォルダと示す", async () => {
    const h = await harness(
        false,
        { kind: "folder", libraryId: "search", path: "/base" },
        answer({ entries: [], totalCount: 0, offset: 0, snapshot: "empty", truncated: false }, "search"),
    );
    try {
        expect(h.host.textContent).toContain("This folder is empty.");
    } finally {
        await h.dispose();
    }
});

it("only schedules visible folders but retains prefetched images and videos", async () => {
    const spy = vi.spyOn(ImageWants.prototype, "setWanted").mockImplementation(() => {});
    const data: FolderListing = {
        entries: [
            { name: "dir", path: "/dir", kind: "folder" },
            { name: "a.zip", path: "/a.zip", kind: "file", file: { archive: true } },
            { name: "i.png", path: "/i.png", kind: "file" },
            { name: "v.mp4", path: "/v.mp4", kind: "file" },
            { name: "offscreen", path: "/offscreen", kind: "folder" },
        ],
        totalCount: 5,
        offset: 0,
        snapshot: "thumb-visible",
        truncated: false,
    };
    const h = await harness(
        false,
        { kind: "folder", libraryId: "thumb-visible", path: "/" },
        answer(data, "thumb-visible"),
    );
    try {
        const last = spy.mock.calls.at(-1);
        if (!last?.[1]) throw new Error("thumbnail demand missing");
        expect([...last[0].keys()]).toEqual(["/dir", "/a.zip", "/i.png", "/v.mp4"]);
        expect([...last[1]]).toEqual(["/dir", "/a.zip"]);
    } finally {
        await h.dispose();
        spy.mockRestore();
    }
});
