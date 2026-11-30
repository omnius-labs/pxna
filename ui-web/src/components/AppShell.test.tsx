// @vitest-environment jsdom
import { QueryClientProvider } from "@tanstack/react-query";
import { RouterProvider } from "@tanstack/react-router";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { forgetUnsavedShelf } from "../library/searchReturn";
import { stubMatchMedia, stubResizeObserver } from "../testing/preferences";
import { loadRouterAt } from "../testing/router";

const mocks = vi.hoisted(() => ({ get: vi.fn() }));

vi.mock("../api/client", async (importOriginal) => ({
    ...(await importOriginal<typeof import("../api/client")>()),
    api: { GET: mocks.get },
}));

let host: HTMLDivElement;
let root: Root;
let restore: () => void = () => {};
let restoreObserver: () => void = () => {};

beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    window.localStorage.clear();
    restoreObserver = stubResizeObserver();
    mocks.get.mockImplementation(async (path: string) => ({
        data:
            path === "/libraries"
                ? { libraries: [{ id: "photos", name: "Photos", readonly: false }] }
                : path === "/shelves"
                  ? { shelves: [] }
                  : {},
        response: { ok: true },
    }));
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

it("puts the toolbar, the tree and the content side by side on a wide screen", async () => {
    await render(false);
    expect(host.querySelector("header")).not.toBeNull();
    expect(host.querySelector("nav[aria-label=Library] [role=tree]")).not.toBeNull();
    expect(host.querySelector("main")).not.toBeNull();
    expect(menuButton()).toBeNull();
    expect(host.querySelector('input[type="search"]')).toBeNull();
});

it("folds the tree into a drawer on a narrow screen, opened by the menu button and closed with Escape", async () => {
    await render(true);
    expect(trees()).toBe(0);
    expect(menuButton()).not.toBeNull();

    await act(async () => menuButton()!.click());
    expect(document.querySelector("[role=dialog] [role=tree]")).not.toBeNull();
    expect(document.querySelector("[role=dialog] section[aria-label=Shelves]")).not.toBeNull();
    expect(document.querySelector('[role=dialog] a[aria-label="New Shelf"]')?.getAttribute("href")).toBe("/search");

    await act(async () => {
        document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
    expect(trees()).toBe(0);
});

const searchLinks = () => [...host.querySelectorAll<HTMLAnchorElement>('header a[aria-label="Search"]')];
const searchHref = () => searchLinks()[0]?.getAttribute("href");

it.each([false, true])(
    "has one search button and no switch between views, on every screen of the frame (narrow=%s)",
    async (narrow) => {
        for (const href of ["/browse/photos/sub", "/search?q=cat", "/browse/photos"]) {
            const router = await render(narrow, href);
            try {
                expect(searchLinks()).toHaveLength(1);
                expect(host.querySelector('nav[aria-label="Switch view"]')).toBeNull();
                // A narrow header shows the name of the open folder or Shelf, so only the wide toolbar has no text of its own.
                if (!narrow) expect(host.querySelector("header")?.textContent).not.toMatch(/Timeline|Search/);
            } finally {
                router.history.destroy();
            }
        }
        // The screen with no folder, shown when there is no Library.
        mocks.get.mockImplementation(async (path: string) => ({
            data: path === "/libraries" ? { libraries: [] } : { shelves: [] },
            response: { ok: true },
        }));
        const router = await render(narrow, "/");
        try {
            expect(router.state.location.pathname).toBe("/");
            expect(searchLinks()).toHaveLength(1);
        } finally {
            router.history.destroy();
        }
    },
);

it("links to search with no conditions first, then to the Unsaved Shelf last used, following the open one", async () => {
    forgetUnsavedShelf();
    const router = await render(false, "/browse/photos/sub");
    try {
        expect(searchHref()).toBe("/search");
        await act(async () => searchLinks()[0]!.click());
        await vi.waitFor(() => expect(router.state.location.href).toBe("/search"));
        await act(async () => router.navigate({ href: "/search?q=cat" }));
        await vi.waitFor(async () => {
            await act(async () => {
                await Promise.resolve();
            });
            expect(searchHref()).toBe("/search?q=cat");
        });
        await act(async () => router.navigate({ href: "/browse/photos" }));
        await vi.waitFor(() => expect(searchHref()).toBe("/search?q=cat"));
        await act(async () => searchLinks()[0]!.click());
        await vi.waitFor(() => expect(router.state.location.href).toBe("/search?q=cat"));
    } finally {
        router.history.destroy();
    }
});

it("広い画面の Shelf は、左の領域にツリーと Shelf の一覧を残し、条件を一覧の上のバーに置く", async () => {
    const router = await render(false, "/search?location=photos%2Fsub");
    try {
        expect(host.querySelector("nav[aria-label=Library] [role=tree]")).not.toBeNull();
        expect(host.querySelector("nav[aria-label=Library] section[aria-label=Shelves]")).not.toBeNull();
        const bar = host.querySelector("main section[aria-label=Conditions]");
        expect(bar?.querySelector('input[type="search"]')).not.toBeNull();
        expect(bar?.textContent).toContain("Photos/sub");
        expect(bar?.textContent).toContain("Do not include subfolders");
        expect(bar?.textContent).toContain("Also look inside archives");
        expect(bar?.textContent).toContain("Unrated");
        expect(bar?.textContent).toContain("Kinds");
    } finally {
        router.history.destroy();
    }
});

it("狭い画面の Shelf は、検索語の欄を常に出し、ほかの条件をシートへ置いて、絞り込んでいる数をボタンに出す", async () => {
    const router = await render(true, "/search?location=photos&flat=1&tag=x&tag=y");
    try {
        expect(host.querySelector('header input[type="search"]')).toBeNull();
        expect(host.querySelector('input[type="search"]')).not.toBeNull();
        const button = host.querySelector<HTMLButtonElement>('button[aria-label^="Conditions"]');
        expect(button?.getAttribute("aria-label")).toBe("Conditions (4)");
        expect(button?.textContent).toBe("4");
        expect(document.querySelector("[role=dialog]")).toBeNull();
        await act(async () => button!.click());
        const sheet = document.querySelector("[role=dialog]");
        expect(sheet?.textContent).toContain("Do not include subfolders");
        expect(sheet?.querySelector('input[type="search"]')).toBeNull();
    } finally {
        router.history.destroy();
    }
});

it("広い画面のツールバーは、表示の名前と Library の名前を文字で出さず、パンくずを Library の直下から始める", async () => {
    const headerText = () => host.querySelector("header")?.textContent ?? "";
    const crumbs = () =>
        [...host.querySelectorAll("header [data-slot=breadcrumb-item]")].map((item) => item.textContent);
    for (const href of ["/timeline", "/search", "/browse/photos"]) {
        const router = await render(false, href);
        try {
            expect(headerText()).not.toMatch(/Timeline|Search|Photos/);
            expect(crumbs()).toEqual([]);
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
    const tree = () => host.querySelector<HTMLElement>("nav[aria-label=Library]")!;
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

it("Shelf の左の領域も、ツリーと同じ幅のつまみを持つ", async () => {
    await render(false, "/search?location=photos");
    expect([...host.querySelectorAll("[role=separator]")].map((item) => item.getAttribute("aria-label"))).toEqual([
        "Tree width",
        "Info panel width",
    ]);
});
