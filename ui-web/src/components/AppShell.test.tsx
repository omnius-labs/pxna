// @vitest-environment jsdom
import { QueryClientProvider } from "@tanstack/react-query";
import { RouterProvider } from "@tanstack/react-router";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { entryPage } from "../testing/entryPages";
import { stubMatchMedia, stubResizeObserver } from "../testing/preferences";
import { loadRouterAt } from "../testing/router";

const mocks = vi.hoisted(() => ({ get: vi.fn(), post: vi.fn() }));

vi.mock("../api/client", async (importOriginal) => ({
    ...(await importOriginal<typeof import("../api/client")>()),
    api: { GET: mocks.get, POST: mocks.post },
}));

/// Answers `GET /shelves` with the given list; every other GET is answered as an empty Library listing.
function answerShelves(list: { shelves: { id: string; name: string }[]; defaultShelfId?: string }) {
    mocks.get.mockImplementation(async (path: string) => ({
        data:
            path === "/libraries"
                ? { libraries: [{ id: "photos", name: "Photos", readonly: false }] }
                : path === "/shelves"
                  ? {
                        ...list,
                        shelves: list.shelves.map((shelf) => ({
                            ...shelf,
                            scope: { locations: [{ libraryId: "photos", path: "/" }], recursive: true },
                            filter: {},
                            display: {},
                        })),
                    }
                  : {},
        response: { ok: true },
    }));
}

let host: HTMLDivElement;
let root: Root;
let restore: () => void = () => {};
let restoreObserver: () => void = () => {};

beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    window.localStorage.clear();
    restoreObserver = stubResizeObserver();
    answerShelves({ shelves: [] });
    mocks.post.mockImplementation(async () => entryPage("photos", []));
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
});

afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    restore();
    restoreObserver();
});

async function render(narrow: boolean, href = "/") {
    restore = stubMatchMedia(narrow);
    const router = await loadRouterAt(href);
    await act(async () =>
        root.render(
            <QueryClientProvider client={router.options.context.queryClient}>
                <RouterProvider router={router} />
            </QueryClientProvider>,
        ),
    );
    await act(async () => {
        await new Promise((done) => setTimeout(done, 0));
    });
    return router;
}

const trees = () => document.querySelectorAll("[role=tree]").length;
const menuButton = () => document.querySelector<HTMLButtonElement>('button[aria-label="Library and Shelf"]');

const leftNav = () => host.querySelector<HTMLElement>('nav[aria-label="Library and Shelf"]');

it("puts the toolbar, the tree and the content side by side on a wide screen", async () => {
    await render(false);
    expect(host.querySelector("header")).not.toBeNull();
    expect(leftNav()?.querySelector("[role=tree]")).not.toBeNull();
    expect(host.querySelector("main")).not.toBeNull();
    expect(menuButton()).toBeNull();
    expect(host.querySelector('input[type="search"]')).toBeNull();
});

it("folds the left area into a drawer on a narrow screen, opened by the menu button and closed with Escape", async () => {
    await render(true);
    expect(trees()).toBe(0);
    expect(menuButton()).not.toBeNull();

    await act(async () => menuButton()!.click());
    expect(document.querySelector("[role=dialog] [role=tablist]")).not.toBeNull();
    expect(document.querySelector("[role=dialog] [role=tree]")).not.toBeNull();
    // The Library tab holds the tree only; the list of Shelves is in the Shelf tab.
    expect(document.querySelector("[role=dialog] section[aria-label=Shelves]")).toBeNull();

    await act(async () => {
        document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
    expect(trees()).toBe(0);
});

const searchButtons = () => [...host.querySelectorAll<HTMLButtonElement>('header button[aria-label="Search"]')];

it.each([false, true])(
    "has one search button and no switch between views, on every screen of the frame (narrow=%s)",
    async (narrow) => {
        answerShelves({ shelves: [{ id: "a", name: "Trips" }] });
        for (const href of ["/browse/photos/sub", "/shelves/a", "/browse/photos"]) {
            const router = await render(narrow, href);
            try {
                expect(searchButtons()).toHaveLength(1);
                expect(searchButtons()[0]?.disabled).toBe(false);
                expect(host.querySelector('nav[aria-label="Switch view"]')).toBeNull();
                // A narrow header shows the name of the open folder or Shelf, so only the wide toolbar has no text of its own.
                if (!narrow) expect(host.querySelector("header")?.textContent).not.toMatch(/Timeline|Search/);
            } finally {
                router.history.destroy();
            }
        }
        // The screen with no folder, shown when there is no Library, has nothing to search.
        mocks.get.mockImplementation(async (path: string) => ({
            data: path === "/libraries" ? { libraries: [] } : { shelves: [] },
            response: { ok: true },
        }));
        const router = await render(narrow, "/");
        try {
            expect(router.state.location.pathname).toBe("/");
            expect(searchButtons()).toHaveLength(1);
            expect(searchButtons()[0]?.disabled).toBe(true);
        } finally {
            router.history.destroy();
        }
    },
);

it("opens the search bar above the listing from the toolbar's button, focuses its name field, and does not follow a link", async () => {
    const router = await render(false, "/browse/photos/sub");
    try {
        expect(host.querySelector("main section[aria-label=Search]")).toBeNull();
        await act(async () => searchButtons()[0]!.click());
        const field = host.querySelector<HTMLInputElement>(
            'main section[aria-label=Search] input[aria-label="Search names"]',
        );
        expect(field).not.toBeNull();
        expect(document.activeElement).toBe(field);
        expect(router.state.location.href).toBe("/browse/photos/sub");
    } finally {
        router.history.destroy();
    }
});

const tabs = () => [...host.querySelectorAll<HTMLAnchorElement>("[role=tablist] [role=tab]")];
const selectedTab = () => tabs().find((tab) => tab.getAttribute("aria-selected") === "true")?.textContent;

it("広い画面の左の領域は、先頭にタブ Library と Shelf を持ち、画面に合うほうを選ぶ", async () => {
    answerShelves({ shelves: [{ id: "a", name: "Trips" }] });
    for (const [href, expected] of [
        ["/browse/photos/sub", "Library"],
        ["/shelves/a", "Shelf"],
    ] as const) {
        const router = await render(false, href);
        try {
            expect(tabs().map((tab) => tab.textContent)).toEqual(["Library", "Shelf"]);
            expect(tabs().map((tab) => tab.getAttribute("href"))).toEqual(["/", "/shelves"]);
            expect(selectedTab()).toBe(expected);
            expect(leftNav()?.firstElementChild?.firstElementChild).toBe(host.querySelector("[role=tablist]"));
        } finally {
            router.history.destroy();
        }
    }
});

it("Library タブはツリーだけを持ち、Shelf タブは Shelf の一覧と、その下の条件パネルを持つ", async () => {
    answerShelves({ shelves: [{ id: "a", name: "Trips" }] });
    let router = await render(false, "/browse/photos/sub");
    try {
        expect(leftNav()?.querySelector("[role=tree]")).not.toBeNull();
        expect(leftNav()?.querySelector("section[aria-label=Shelves]")).toBeNull();
        expect(leftNav()?.querySelector("section[aria-label=Conditions]")).toBeNull();
    } finally {
        router.history.destroy();
    }
    router = await render(false, "/shelves/a");
    try {
        expect(leftNav()?.querySelector("[role=tree]")).toBeNull();
        const list = leftNav()?.querySelector("section[aria-label=Shelves]");
        expect(list?.textContent).toContain("Trips");
        expect(list?.querySelector('button[aria-label="New Shelf"]')).not.toBeNull();
        // The panel is below the list, in the left area, and the listing has no conditions bar above it.
        const panel = leftNav()?.querySelector("section[aria-label=Conditions]");
        expect(panel).not.toBeNull();
        expect(list!.compareDocumentPosition(panel!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
        expect(host.querySelector("main section[aria-label=Conditions]")).toBeNull();
        expect(panel?.querySelector('input[aria-label="Exclusion pattern"]')).not.toBeNull();
        expect(panel?.textContent).toContain("Target");
        expect(panel?.textContent).toContain("Narrowing");
        expect(panel?.textContent).toContain("Unrated");
        expect(panel?.textContent).toContain("Kinds");
    } finally {
        router.history.destroy();
    }
});

it("タブを切り替えると、タブごとに最後に開いた場所を開く", async () => {
    answerShelves({
        shelves: [
            { id: "a", name: "Trips" },
            { id: "b", name: "Cats" },
            { id: "c", name: "Dogs" },
        ],
        defaultShelfId: "c",
    });
    const router = await render(false, "/browse/photos/sub");
    try {
        // Nothing is saved for the Shelf tab yet, so it opens the default Shelf.
        await act(async () => tabs()[1]!.click());
        await vi.waitFor(() => expect(router.state.location.pathname).toBe("/shelves/c"));
        expect(selectedTab()).toBe("Shelf");
        await act(async () => router.navigate({ href: "/shelves/b" }));
        await vi.waitFor(() => expect(window.localStorage.getItem("pxna.lastShelf")).toBe('{"id":"b"}'));

        // The Library tab opens the folder last opened, which the Shelf screens did not replace.
        await act(async () => tabs()[0]!.click());
        await vi.waitFor(() => expect(router.state.location.pathname).toBe("/browse/photos/sub"));
        expect(selectedTab()).toBe("Library");
        expect(window.localStorage.getItem("pxna.lastFolder")).toBe('{"libraryId":"photos","path":"/sub"}');

        // The Shelf tab opens the Shelf last opened.
        await act(async () => tabs()[1]!.click());
        await vi.waitFor(() => expect(router.state.location.pathname).toBe("/shelves/b"));
    } finally {
        router.history.destroy();
    }
});

it("最後の Shelf が消えていれば既定の Shelf、なければ先頭の Shelf、Shelf がなければ作るボタンと空の一覧を出す", async () => {
    window.localStorage.setItem("pxna.lastShelf", '{"id":"gone"}');
    answerShelves({
        shelves: [
            { id: "a", name: "Trips" },
            { id: "b", name: "Cats" },
        ],
        defaultShelfId: "b",
    });
    let router = await render(false, "/shelves");
    try {
        expect(router.state.location.pathname).toBe("/shelves/b");
    } finally {
        router.history.destroy();
    }
    answerShelves({ shelves: [{ id: "a", name: "Trips" }] });
    router = await render(false, "/shelves");
    try {
        expect(router.state.location.pathname).toBe("/shelves/a");
    } finally {
        router.history.destroy();
    }
    answerShelves({ shelves: [] });
    router = await render(false, "/shelves");
    try {
        expect(router.state.location.pathname).toBe("/shelves");
        expect(selectedTab()).toBe("Shelf");
        expect(leftNav()?.querySelector('section[aria-label=Shelves] button[aria-label="New Shelf"]')).not.toBeNull();
        expect(leftNav()?.textContent).toContain("There are no Shelves.");
        expect(host.querySelector("main")?.textContent).toContain("Create a Shelf");
        expect(leftNav()?.querySelector("section[aria-label=Conditions]")).toBeNull();
    } finally {
        router.history.destroy();
    }
});

it("開いているタブをもう一度押しても、何も開き直さない", async () => {
    answerShelves({ shelves: [{ id: "a", name: "Trips" }] });
    const router = await render(false, "/shelves/a");
    try {
        window.localStorage.setItem("pxna.lastShelf", '{"id":"zzz"}');
        await act(async () => tabs()[1]!.click());
        expect(router.state.location.pathname).toBe("/shelves/a");
    } finally {
        router.history.destroy();
    }
});

it("狭い画面のドロワーも、同じタブ、Shelf の一覧、条件パネルを持ち、タブを切り替えても開いたままにする", async () => {
    answerShelves({ shelves: [{ id: "a", name: "Trips" }] });
    const router = await render(true, "/shelves/a");
    try {
        expect(document.querySelector("[role=dialog]")).toBeNull();
        // The header has no row of conditions of its own.
        expect(host.querySelector('input[type="search"]')).toBeNull();
        expect(host.querySelector('button[aria-label^="Conditions"]')).toBeNull();
        await act(async () => menuButton()!.click());
        const drawer = document.querySelector("[role=dialog]")!;
        expect([...drawer.querySelectorAll("[role=tab]")].map((tab) => tab.textContent)).toEqual(["Library", "Shelf"]);
        expect(drawer.querySelector("section[aria-label=Shelves]")?.textContent).toContain("Trips");
        const panel = drawer.querySelector("section[aria-label=Conditions]");
        expect(panel?.querySelector('input[aria-label="Exclusion pattern"]')).not.toBeNull();
        expect(panel?.textContent).toContain("Target");

        // Switching the tab changes the listing and keeps the drawer open on the other tab.
        await act(async () => drawer.querySelector<HTMLElement>('[role=tab][data-tab="library"]')!.click());
        await vi.waitFor(() => expect(router.state.location.pathname).toBe("/browse/photos"));
        await vi.waitFor(() => expect(document.querySelector("[role=dialog] [role=tree]")).not.toBeNull());
        expect(document.querySelector("[role=dialog] section[aria-label=Conditions]")).toBeNull();

        // Choosing a Shelf closes it.
        await act(async () =>
            document.querySelector<HTMLElement>('[role=dialog] [role=tab][data-tab="shelf"]')!.click(),
        );
        await vi.waitFor(() => expect(router.state.location.pathname).toBe("/shelves/a"));
        await act(async () => {
            document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
        });
        expect(document.querySelector("[role=dialog]")).toBeNull();
    } finally {
        router.history.destroy();
    }
});

it("狭い画面のドロワーは、タブの切り替えが遅れて完了しても開いたままにする", async () => {
    const router = await render(true, "/browse/photos");
    try {
        await act(async () => menuButton()!.click());
        // The Shelf tab's loader waits for the list of Shelves, which answers late.
        let answer: () => void = () => {};
        const late = new Promise<void>((done) => {
            answer = done;
        });
        router.options.context.queryClient.removeQueries({ queryKey: ["shelves"] });
        const before = mocks.get.getMockImplementation()!;
        mocks.get.mockImplementation(async (path: string) => {
            if (path === "/shelves") await late;
            return before(path);
        });
        await act(async () =>
            document.querySelector<HTMLElement>('[role=dialog] [role=tab][data-tab="shelf"]')!.click(),
        );
        // Still waiting: the Shelf tab's content has not arrived.
        expect(document.querySelector("[role=dialog] section[aria-label=Shelves]")).toBeNull();
        // Far more time than any fixed window passes before the answer arrives.
        const now = Date.now();
        const clock = vi.spyOn(Date, "now").mockReturnValue(now + 60_000);
        await act(async () => {
            answer();
            await new Promise((done) => setTimeout(done, 0));
        });
        clock.mockRestore();
        await vi.waitFor(() => expect(router.state.location.pathname).toBe("/shelves"));
        expect(document.querySelector("[role=dialog] section[aria-label=Shelves]")).not.toBeNull();
    } finally {
        router.history.destroy();
    }
});

it("狭い画面で、遷移が終わる前にドロワーを閉じたなら、着いた画面でドロワーを開き直さない", async () => {
    answerShelves({ shelves: [{ id: "a", name: "Trips" }] });
    const router = await render(true, "/browse/photos");
    try {
        await act(async () => menuButton()!.click());
        // Hold the Shelf tab's load, press the tab, and close the drawer while the transition is pending.
        router.options.context.queryClient.removeQueries({ queryKey: ["shelves"] });
        let answer: () => void = () => {};
        const late = new Promise<void>((done) => {
            answer = done;
        });
        const before = mocks.get.getMockImplementation()!;
        mocks.get.mockImplementation(async (path: string) => {
            if (path === "/shelves") await late;
            return before(path);
        });
        await act(async () =>
            document.querySelector<HTMLElement>('[role=dialog] [role=tab][data-tab="shelf"]')!.click(),
        );
        await act(async () => {
            document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
        });
        expect(document.querySelector("[role=dialog]")).toBeNull();
        await act(async () => {
            answer();
            await new Promise((done) => setTimeout(done, 0));
        });
        await vi.waitFor(() => expect(router.state.location.pathname).toBe("/shelves/a"));
        expect(host.querySelector("header")?.textContent).toContain("Trips");
        expect(document.querySelector("[role=dialog]")).toBeNull();
    } finally {
        router.history.destroy();
    }
});

it("狭い画面で、保存していない変更の確認で編集を続けたなら、後で別の経路で開いた画面でドロワーを開かない", async () => {
    answerShelves({ shelves: [{ id: "a", name: "Trips" }] });
    const router = await render(true, "/shelves/a");
    try {
        await act(async () => menuButton()!.click());
        await act(async () => document.querySelector<HTMLElement>("#shelf-panel-kind-video")!.click());
        await act(async () =>
            document.querySelector<HTMLElement>('[role=dialog] [role=tab][data-tab="library"]')!.click(),
        );
        await vi.waitFor(() => expect(document.querySelector("[role=alertdialog]")).not.toBeNull());
        await act(async () =>
            [...document.querySelectorAll<HTMLElement>("[role=alertdialog] button")]
                .find((button) => button.textContent === "Keep editing")!
                .click(),
        );
        expect(router.state.location.pathname).toBe("/shelves/a");
        // Something else opens another screen later, and the discard question is answered there.
        void router.navigate({ href: "/browse/photos" });
        await vi.waitFor(() => expect(document.querySelector("[role=alertdialog]")).not.toBeNull());
        await act(async () =>
            [...document.querySelectorAll<HTMLElement>("[role=alertdialog] button")]
                .find((button) => button.textContent === "Discard")!
                .click(),
        );
        await vi.waitFor(() => expect(router.state.location.pathname).toBe("/browse/photos"));
        expect(document.querySelector("[role=dialog]")).toBeNull();
    } finally {
        router.history.destroy();
    }
});

it("狭い画面で、保存していない変更の確認で破棄を選んだなら、着いた画面でドロワーを開いたままにする", async () => {
    answerShelves({ shelves: [{ id: "a", name: "Trips" }] });
    const router = await render(true, "/shelves/a");
    try {
        await act(async () => menuButton()!.click());
        await act(async () => document.querySelector<HTMLElement>("#shelf-panel-kind-video")!.click());
        await act(async () =>
            document.querySelector<HTMLElement>('[role=dialog] [role=tab][data-tab="library"]')!.click(),
        );
        await vi.waitFor(() => expect(document.querySelector("[role=alertdialog]")).not.toBeNull());
        await act(async () =>
            [...document.querySelectorAll<HTMLElement>("[role=alertdialog] button")]
                .find((button) => button.textContent === "Discard")!
                .click(),
        );
        await vi.waitFor(() => expect(router.state.location.pathname).toBe("/browse/photos"));
        await vi.waitFor(() => expect(document.querySelector("[role=dialog] [role=tree]")).not.toBeNull());
    } finally {
        router.history.destroy();
    }
});

it("広い画面の条件パネルは、取っ手で高さを変え、見出しで畳み、どちらも端末に保存して、再訪で復元する", async () => {
    answerShelves({ shelves: [{ id: "a", name: "Trips" }] });
    await render(false, "/shelves/a");
    const body = () => host.querySelector<HTMLElement>("section[aria-label=Conditions] > div:last-child");
    const handle = () => separator("Conditions panel height");
    expect(body()?.style.height).toBe("280px");
    await act(async () => handle().dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", bubbles: true })));
    expect(body()?.style.height).toBe("296px");
    expect(window.localStorage.getItem("pxna.conditionsHeight")).toBe("296");

    await act(async () => host.querySelector<HTMLElement>("section[aria-label=Conditions] h2 button")!.click());
    expect(body()).toBeNull();
    expect(window.localStorage.getItem("pxna.conditionsFolded")).toBe("true");

    await act(async () => root.unmount());
    root = createRoot(host);
    await render(false, "/shelves/a");
    expect(host.querySelector("section[aria-label=Conditions] h2 button")?.getAttribute("aria-expanded")).toBe("false");
    await act(async () => host.querySelector<HTMLElement>("section[aria-label=Conditions] h2 button")!.click());
    expect(body()?.style.height).toBe("296px");
});

it("広い画面のツールバーは、表示の名前と Library の名前を文字で出さず、パンくずを Library の直下から始める", async () => {
    const headerText = () => host.querySelector("header")?.textContent ?? "";
    const crumbs = () =>
        [...host.querySelectorAll("header [data-slot=breadcrumb-item]")].map((item) => item.textContent);
    answerShelves({ shelves: [{ id: "a", name: "Trips" }] });
    for (const [href, expected] of [
        ["/shelves/a", ["Trips"]],
        ["/browse/photos", []],
    ] as const) {
        const router = await render(false, href);
        try {
            expect(headerText()).not.toMatch(/Timeline|Search|Photos/);
            expect(crumbs()).toEqual(expected);
        } finally {
            router.history.destroy();
        }
    }
    const router = await render(false, "/browse/photos/sub");
    try {
        expect(crumbs()).toEqual(["sub"]);
    } finally {
        router.history.destroy();
    }
});

const panel = () => host.querySelector<HTMLElement>("aside[aria-label='Info panel']");
const toggle = () => host.querySelector<HTMLButtonElement>("button[aria-label='Info panel']");

it("広い画面では、内容の右に情報パネルを開いた状態で出し、ボタンで畳み、リロードの後も畳んだままにする", async () => {
    await render(false, "/browse/photos");
    expect(panel()?.textContent).toBe("Choose an item to see its details.");
    expect(host.querySelector("main")?.nextElementSibling?.nextElementSibling).toBe(panel());
    expect(toggle()?.getAttribute("aria-pressed")).toBe("true");

    await act(async () => toggle()?.click());
    expect(panel()).toBeNull();
    expect(toggle()?.getAttribute("aria-pressed")).toBe("false");
    expect(window.localStorage.getItem("pxna.infoPanelOpen")).toBe("false");

    // リロードに当たる、描き直し。
    await act(async () => root.unmount());
    root = createRoot(host);
    await render(false, "/browse/photos");
    expect(panel()).toBeNull();

    await act(async () => toggle()?.click());
    expect(panel()).not.toBeNull();
    expect(window.localStorage.getItem("pxna.infoPanelOpen")).toBe("true");
});

it("狭い画面では、情報パネルもボタンも出さない", async () => {
    await render(true, "/browse/photos");
    expect(panel()).toBeNull();
    expect(toggle()).toBeNull();
});

const drag = async (handle: HTMLElement, from: number, to: number) => {
    const fire = (type: string, clientX: number) =>
        act(async () => handle.dispatchEvent(new MouseEvent(type, { bubbles: true, clientX })));
    await fire("pointerdown", from);
    await fire("pointermove", to);
    await fire("pointerup", to);
};
const separator = (label: string) => host.querySelector<HTMLElement>(`[role=separator][aria-label='${label}']`)!;

it("ツリーの端のドラッグで幅を変え、端末に保存し、再訪で復元する", async () => {
    await render(false, "/browse/photos");
    const tree = () => leftNav()!;
    expect(tree().style.width).toBe("224px");
    await drag(separator("Tree width"), 224, 300);
    expect(tree().style.width).toBe("300px");
    expect(window.localStorage.getItem("pxna.treeWidth")).toBe("300");
    await drag(separator("Tree width"), 300, 5000);
    expect(tree().style.width).toBe("480px");
    await act(async () => root.unmount());
    root = createRoot(host);
    await render(false, "/browse/photos");
    expect(tree().style.width).toBe("480px");
});

it("情報パネルは左端を左へ動かすと広がり、矢印キーでも変えられる", async () => {
    await render(false, "/browse/photos");
    const aside = () => host.querySelector<HTMLElement>("aside[aria-label='Info panel']")!;
    expect(aside().style.width).toBe("288px");
    await drag(separator("Info panel width"), 1000, 900);
    expect(aside().style.width).toBe("388px");
    expect(window.localStorage.getItem("pxna.infoPanelWidth")).toBe("388");
    await act(async () =>
        separator("Info panel width").dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowLeft", bubbles: true })),
    );
    expect(aside().style.width).toBe("404px");
});

it("Shelf の左の領域も、ツリーと同じ幅のつまみを持ち、条件パネルの高さのつまみを加える", async () => {
    answerShelves({ shelves: [{ id: "a", name: "Trips" }] });
    await render(false, "/shelves/a");
    expect([...host.querySelectorAll("[role=separator]")].map((item) => item.getAttribute("aria-label"))).toEqual([
        "Conditions panel height",
        "Tree width",
        "Info panel width",
    ]);
});

// jsdom does not lay out, so these check the classes that keep the page still; the scrolling itself was checked in a browser.
it("外枠は、近くに包含ブロックのない絶対配置の子孫を包んで切り取り、ページ自体をスクロールさせない", async () => {
    answerShelves({ shelves: [{ id: "a", name: "Trips" }] });
    await render(false, "/shelves/a");
    const frame = host.querySelector("header")?.parentElement;
    expect(frame?.classList).toContain("relative");
    expect(frame?.classList).toContain("overflow-clip");
    // The fields' `sr-only` legends stay inside the scrolled body of the conditions panel, and the list of Shelves likewise.
    expect(host.querySelector("section[aria-label=Conditions] > div:last-child")?.classList).toContain("relative");
    expect(leftNav()?.querySelector("section[aria-label=Shelves]")?.closest(".overflow-y-auto")?.classList).toContain(
        "relative",
    );
});

it("狭い画面の外枠も、絶対配置の子孫を包んで切り取る", async () => {
    await render(true);
    const frame = host.querySelector("header")?.parentElement;
    expect(frame?.classList).toContain("relative");
    expect(frame?.classList).toContain("overflow-clip");
});
