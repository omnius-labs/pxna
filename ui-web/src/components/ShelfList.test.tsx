// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ERROR_TOAST } from "../library/notify";
import { librariesQuery } from "../library/queries";
import { type ShelfList as CachedShelves, type Shelf, shelvesQuery } from "../library/shelves";
import { stubMatchMedia, stubResizeObserver } from "../testing/preferences";
import { movedOrder, ShelfList } from "./ShelfList";

const { navigate, api, toast } = vi.hoisted(() => ({
    navigate: vi.fn(),
    api: { PUT: vi.fn(), DELETE: vi.fn(), POST: vi.fn() },
    toast: { error: vi.fn(), success: vi.fn(), info: vi.fn() },
}));
vi.mock("@tanstack/react-router", () => ({ useNavigate: () => navigate }));
vi.mock("../api/client", async (original) => ({
    ...(await original<typeof import("../api/client")>()),
    api,
}));
vi.mock("sonner", () => ({ toast }));

const shelf = (id: string, name: string): Shelf => ({
    id,
    name,
    type: "normal",
    scope: { locations: [{ libraryId: "photos", path: "/" }], excludePatterns: [] },
    filter: {},
    display: {},
});
const ok = (data: unknown, status = 200) => ({ data, response: new Response(null, { status }) });
const failed = () => ({ error: { code: "InvalidRequest" }, response: new Response(null, { status: 400 }) });

const host = document.createElement("div");
const root = createRoot(host);
let client: QueryClient;

let restore: () => void = () => {};
let restoreObserver: () => void = () => {};
beforeEach(() => {
    restoreObserver = stubResizeObserver();
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    document.body.append(host);
    client = new QueryClient();
    navigate.mockReset();
    api.PUT.mockReset();
    api.DELETE.mockReset();
    api.POST.mockReset();
    toast.error.mockReset();
});
afterEach(async () => {
    await act(async () => root.render(null));
    client.clear();
    host.remove();
    restore();
    restoreObserver();
});

async function render(currentId?: string, onOpen?: () => void, narrow = false) {
    restore = stubMatchMedia(narrow);
    await act(async () =>
        root.render(
            <QueryClientProvider client={client}>
                <ShelfList currentId={currentId} onOpen={onOpen} />
            </QueryClientProvider>,
        ),
    );
}
const links = () => [...host.querySelectorAll("li a")];
const names = () => (client.getQueryData<CachedShelves>(shelvesQuery.queryKey)?.shelves ?? []).map((item) => item.name);
const click = (element: Element) =>
    act(async () => element.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, button: 0 })));
const menu = async (name: string) => {
    const link = links().find((item) => item.textContent === name)!;
    await act(async () => link.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, button: 2 })));
};
const choose = async (label: string) => {
    const item = [...document.querySelectorAll('[role="menuitem"]')].find(
        (candidate) => candidate.textContent === label,
    );
    await act(async () => (item as HTMLElement).click());
    await act(async () => new Promise((done) => requestAnimationFrame(() => done(undefined))));
};
const button = (label: string) =>
    [...document.querySelectorAll<HTMLButtonElement>("[role=dialog] button, [role=alertdialog] button")].find(
        (candidate) => candidate.textContent === label,
    )!;
const type = async (value: string) => {
    const input = document.querySelector<HTMLInputElement>('[role=dialog] input[aria-label="Name"]')!;
    await act(async () => {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
        input.dispatchEvent(new Event("input", { bubbles: true }));
    });
};
const drag = async (from: string, to: string) => {
    const source = links().find((item) => item.textContent === from)!;
    const target = links()
        .find((item) => item.textContent === to)!
        .closest("li")!;
    const dataTransfer = { effectAllowed: "", setData: () => {}, getData: () => "" };
    await act(async () => {
        source.dispatchEvent(Object.assign(new Event("dragstart", { bubbles: true }), { dataTransfer }));
    });
    await act(async () => {
        target.dispatchEvent(
            Object.assign(new Event("dragover", { bubbles: true, cancelable: true }), { dataTransfer }),
        );
        target.dispatchEvent(Object.assign(new Event("drop", { bubbles: true, cancelable: true }), { dataTransfer }));
    });
};

it("lists the Shelves in the order the daemon returns them under their own heading, highlighting the open one", async () => {
    client.setQueryData(shelvesQuery.queryKey, {
        shelves: [shelf("t", "Timeline"), shelf("b", "Books"), shelf("a", "Albums")],
    });
    await render("b");
    expect(host.querySelector("h2")?.textContent).toBe("Shelves");
    expect(links().map((link) => link.textContent)).toEqual(["Timeline", "Books", "Albums"]);
    expect(links().map((link) => link.getAttribute("href"))).toEqual(["/shelves/t", "/shelves/b", "/shelves/a"]);
    expect(
        links()
            .filter((link) => link.getAttribute("aria-current") === "page")
            .map((link) => link.textContent),
    ).toEqual(["Books"]);
});

it("opens a Shelf with its URL and tells the drawer to close", async () => {
    client.setQueryData(shelvesQuery.queryKey, { shelves: [shelf("t", "Timeline")] });
    const onOpen = vi.fn();
    await render(undefined, onOpen);
    await click(links()[0]!);
    expect(navigate).toHaveBeenCalledWith({ href: "/shelves/t" });
    expect(onOpen).toHaveBeenCalledTimes(1);
});

it("asks for a name and a type from the create button, creates the Shelf, and opens it, leaving the drawer open", async () => {
    client.setQueryData(shelvesQuery.queryKey, { shelves: [] });
    client.setQueryData(librariesQuery.queryKey, [
        { id: "photos", name: "Photos", readonly: false },
        { id: "videos", name: "Videos", readonly: false },
    ]);
    const onOpen = vi.fn();
    await render(undefined, onOpen);
    expect(host.textContent).toContain("There are no Shelves.");
    await click(host.querySelector('button[aria-label="New Shelf"]') as HTMLElement);
    expect(navigate).not.toHaveBeenCalled();
    expect(document.querySelector('[role=dialog] [role=radiogroup][aria-label="Type"]')?.textContent).toContain(
        "Timeline",
    );

    api.POST.mockResolvedValue(ok({ ...shelf("n1", "Walk"), type: "timeline" }, 201));
    await type(" Walk ");
    await act(async () =>
        (document.querySelector<HTMLElement>('[role=dialog] [role="radio"][value="timeline"]') as HTMLElement).click(),
    );
    await act(async () => button("Create").click());
    expect(api.POST).toHaveBeenCalledWith("/shelves", {
        body: {
            name: "Walk",
            type: "timeline",
            scope: {
                locations: [
                    { libraryId: "photos", path: "/" },
                    { libraryId: "videos", path: "/" },
                ],
                excludePatterns: [
                    "**/@eaDir/**",
                    "**/._*",
                    "**/#recycle/**",
                    "**/#snapshot/**",
                    "**/.stversions/**",
                    "**/.stfolder/**",
                ],
            },
            filter: { kinds: ["image", "video"] },
            display: {},
        },
    });
    expect(navigate).toHaveBeenCalledWith({ href: "/shelves/n1" });
    expect(onOpen).not.toHaveBeenCalled();
    expect(names()).toEqual(["Walk"]);
});

it("creates a normal Shelf of the roots of every Library without their descendants by default", async () => {
    client.setQueryData(shelvesQuery.queryKey, { shelves: [] });
    client.setQueryData(librariesQuery.queryKey, [{ id: "photos", name: "Photos", readonly: false }]);
    await render();
    await click(host.querySelector('button[aria-label="New Shelf"]') as HTMLElement);
    api.POST.mockResolvedValue(ok(shelf("n2", "Books"), 201));
    await type("Books");
    await act(async () => button("Create").click());
    expect(api.POST).toHaveBeenCalledWith("/shelves", {
        body: {
            name: "Books",
            type: "normal",
            scope: {
                locations: [{ libraryId: "photos", path: "/" }],
                excludePatterns: [
                    "**/@eaDir/**",
                    "**/._*",
                    "**/#recycle/**",
                    "**/#snapshot/**",
                    "**/.stversions/**",
                    "**/.stfolder/**",
                ],
            },
            filter: {},
            display: {},
        },
    });
    expect(navigate).toHaveBeenCalledWith({ href: "/shelves/n2" });
});

it("keeps the dialog and shows a toast when creating fails", async () => {
    client.setQueryData(shelvesQuery.queryKey, { shelves: [] });
    client.setQueryData(librariesQuery.queryKey, [{ id: "photos", name: "Photos", readonly: false }]);
    await render();
    await click(host.querySelector('button[aria-label="New Shelf"]') as HTMLElement);
    api.POST.mockResolvedValue(failed());
    await type("Books");
    await act(async () => button("Create").click());
    expect(toast.error).toHaveBeenCalled();
    expect(document.querySelector("[role=dialog]")).not.toBeNull();
    expect(navigate).not.toHaveBeenCalled();
});

it("has no row for a search: the list holds the Shelves only, with the open one highlighted", async () => {
    client.setQueryData(shelvesQuery.queryKey, { shelves: [shelf("t", "Timeline")] });
    await render("t");
    expect(host.querySelectorAll("section[aria-label=Shelves] > ul > li")).toHaveLength(1);
    expect(host.querySelector("[aria-current=page]")?.textContent).toBe("Timeline");
    expect(host.textContent).not.toContain("Search");
});

it("renames a Shelf from its menu by replacing it whole", async () => {
    client.setQueryData(shelvesQuery.queryKey, { shelves: [shelf("t", "Timeline"), shelf("b", "Books")] });
    api.PUT.mockResolvedValue(ok({ ...shelf("b", "Comics") }));
    await render();
    await menu("Books");
    await choose("Rename");
    await type("  Comics ");
    await act(async () => button("Rename").click());
    expect(api.PUT).toHaveBeenCalledWith("/shelves/{shelfId}", {
        params: { path: { shelfId: "b" } },
        body: { name: "Comics", type: "normal", scope: shelf("b", "").scope, filter: {}, display: {} },
    });
    expect(names()).toEqual(["Timeline", "Comics"]);
    expect(document.querySelector("[role=dialog]")).toBeNull();
});

it("deletes a Shelf from its menu after a confirmation", async () => {
    client.setQueryData(shelvesQuery.queryKey, { shelves: [shelf("t", "Timeline"), shelf("b", "Books")] });
    api.DELETE.mockResolvedValue(ok(undefined, 204));
    await render();
    await menu("Books");
    await choose("Delete");
    expect(document.querySelector("[role=alertdialog]")?.textContent).toContain("Delete the Shelf “Books”?");
    await act(async () => button("Delete").click());
    expect(api.DELETE).toHaveBeenCalledWith("/shelves/{shelfId}", { params: { path: { shelfId: "b" } } });
    expect(names()).toEqual(["Timeline"]);
});

it("reorders the Shelves by dragging one onto another", async () => {
    client.setQueryData(shelvesQuery.queryKey, {
        shelves: [shelf("t", "Timeline"), shelf("b", "Books"), shelf("a", "Albums")],
    });
    api.PUT.mockResolvedValue(ok({ shelves: [shelf("a", "Albums"), shelf("t", "Timeline"), shelf("b", "Books")] }));
    await render();
    await drag("Albums", "Timeline");
    expect(api.PUT).toHaveBeenCalledWith("/shelves/order", { body: { ids: ["a", "t", "b"] } });
    expect(names()).toEqual(["Albums", "Timeline", "Books"]);
});

it("moves a Shelf up or down from its menu, sent as the reorder that dragging sends", async () => {
    const all = [shelf("t", "Timeline"), shelf("b", "Books"), shelf("a", "Albums")];
    client.setQueryData(shelvesQuery.queryKey, { shelves: all });
    api.PUT.mockImplementation(async (_route: string, options: { body: { ids: string[] } }) =>
        ok({ shelves: options.body.ids.map((id) => all.find((item) => item.id === id)) }),
    );
    await render();
    const items = () => [...document.querySelectorAll('[role="menuitem"]')].map((item) => item.textContent);
    await menu("Timeline");
    expect(items()).toEqual(["Rename", "Move down", "Delete"]);
    await choose("Move down");
    expect(api.PUT).toHaveBeenLastCalledWith("/shelves/order", { body: { ids: ["b", "t", "a"] } });
    expect(names()).toEqual(["Books", "Timeline", "Albums"]);
    await menu("Timeline");
    expect(items()).toEqual(["Rename", "Move up", "Move down", "Delete"]);
    await choose("Move down");
    expect(api.PUT).toHaveBeenLastCalledWith("/shelves/order", { body: { ids: ["b", "a", "t"] } });
    await menu("Timeline");
    expect(items()).toEqual(["Rename", "Move up", "Delete"]);
    await choose("Move up");
    expect(api.PUT).toHaveBeenLastCalledWith("/shelves/order", { body: { ids: ["b", "t", "a"] } });
    expect(names()).toEqual(["Books", "Timeline", "Albums"]);
});

it("leaves the list as it was and shows a toast when a rename, a delete, or a reorder fails", async () => {
    client.setQueryData(shelvesQuery.queryKey, { shelves: [shelf("t", "Timeline"), shelf("b", "Books")] });
    api.PUT.mockResolvedValue(failed());
    api.DELETE.mockResolvedValue(failed());
    await render();
    await drag("Books", "Timeline");
    expect(toast.error).toHaveBeenLastCalledWith("Could not reorder the Shelves.", ERROR_TOAST);
    await menu("Books");
    await choose("Delete");
    await act(async () => button("Delete").click());
    expect(toast.error).toHaveBeenLastCalledWith("Could not delete the Shelf.", ERROR_TOAST);
    await menu("Books");
    await choose("Rename");
    await type("Comics");
    await act(async () => button("Rename").click());
    expect(toast.error).toHaveBeenLastCalledWith("Could not rename the Shelf.", ERROR_TOAST);
    expect(document.querySelector("[role=dialog]")).not.toBeNull();
    expect(names()).toEqual(["Timeline", "Books"]);
});

it("gives each Shelf's name its full text in title, for a name cut short", async () => {
    const name = "A Shelf with a name far longer than the left area is wide";
    client.setQueryData(shelvesQuery.queryKey, { shelves: [shelf("l", name)] });
    await render();
    expect(links()[0]?.querySelector("[title]")?.getAttribute("title")).toBe(name);
});

it("offers no menu or dragging on a narrow screen", async () => {
    client.setQueryData(shelvesQuery.queryKey, { shelves: [shelf("t", "Timeline")] });
    await render(undefined, undefined, true);
    expect(links()[0]?.getAttribute("draggable")).toBe("false");
    await menu("Timeline");
    expect(document.querySelector('[role="menu"]')).toBeNull();
    expect(host.querySelector('button[aria-label="New Shelf"]')).not.toBeNull();
});

it("moves a Shelf before a later one and after an earlier one", () => {
    expect(movedOrder(["a", "b", "c"], "c", "a")).toEqual(["c", "a", "b"]);
    expect(movedOrder(["a", "b", "c"], "a", "c")).toEqual(["b", "c", "a"]);
    expect(movedOrder(["a", "b", "c"], "b", "b")).toEqual(["a", "b", "c"]);
});
