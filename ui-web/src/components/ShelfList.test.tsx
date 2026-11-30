// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { type ShelfList as CachedShelves, type Shelf, shelvesQuery } from "../library/shelves";
import { stubMatchMedia } from "../testing/preferences";
import { movedOrder, ShelfList } from "./ShelfList";

const { navigate, api, toast } = vi.hoisted(() => ({
    navigate: vi.fn(),
    api: { PUT: vi.fn(), DELETE: vi.fn() },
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
    scope: { starts: [{ libraryId: "photos", path: "/" }] },
    filter: {},
    display: {},
});
const ok = (data: unknown, status = 200) => ({ data, response: new Response(null, { status }) });
const failed = () => ({ error: { code: "InvalidRequest" }, response: new Response(null, { status: 400 }) });

const host = document.createElement("div");
const root = createRoot(host);
let client: QueryClient;

let restore: () => void = () => {};
beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    document.body.append(host);
    client = new QueryClient();
    navigate.mockReset();
    api.PUT.mockReset();
    api.DELETE.mockReset();
    toast.error.mockReset();
});
afterEach(async () => {
    await act(async () => root.render(null));
    client.clear();
    host.remove();
    restore();
});

async function render(currentId?: string, onOpen?: () => void, narrow = false, unsaved = false) {
    restore = stubMatchMedia(narrow);
    await act(async () =>
        root.render(
            <QueryClientProvider client={client}>
                <ShelfList currentId={currentId} onOpen={onOpen} unsaved={unsaved} />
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

it("opens an Unsaved Shelf with no conditions from the create button, and leaves the drawer open for its conditions", async () => {
    client.setQueryData(shelvesQuery.queryKey, { shelves: [] });
    const onOpen = vi.fn();
    await render(undefined, onOpen);
    expect(host.textContent).toContain("There are no Shelves.");
    const create = host.querySelector('a[aria-label="New Shelf"]')!;
    expect(create.getAttribute("href")).toBe("/search");
    await click(create);
    expect(navigate).toHaveBeenCalledWith({ href: "/search" });
    expect(onOpen).not.toHaveBeenCalled();
});

it("shows an open Unsaved Shelf as the row Search above the Shelves, highlighted", async () => {
    client.setQueryData(shelvesQuery.queryKey, { shelves: [shelf("t", "Timeline")] });
    await render(undefined, undefined, false, true);
    const row = host.querySelector("[aria-current=page]");
    expect(row?.textContent).toBe("Search");
    expect(row?.compareDocumentPosition(links()[0]!)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    await render("t", undefined, false, false);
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
        body: { name: "Comics", scope: shelf("b", "").scope, filter: {}, display: {} },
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

it("leaves the list as it was and shows a toast when a rename, a delete, or a reorder fails", async () => {
    client.setQueryData(shelvesQuery.queryKey, { shelves: [shelf("t", "Timeline"), shelf("b", "Books")] });
    api.PUT.mockResolvedValue(failed());
    api.DELETE.mockResolvedValue(failed());
    await render();
    await drag("Books", "Timeline");
    expect(toast.error).toHaveBeenLastCalledWith("Could not reorder the Shelves.");
    await menu("Books");
    await choose("Delete");
    await act(async () => button("Delete").click());
    expect(toast.error).toHaveBeenLastCalledWith("Could not delete the Shelf.");
    await menu("Books");
    await choose("Rename");
    await type("Comics");
    await act(async () => button("Rename").click());
    expect(toast.error).toHaveBeenLastCalledWith("Could not rename the Shelf.");
    expect(document.querySelector("[role=dialog]")).not.toBeNull();
    expect(names()).toEqual(["Timeline", "Books"]);
});

it("offers no menu or dragging on a narrow screen", async () => {
    client.setQueryData(shelvesQuery.queryKey, { shelves: [shelf("t", "Timeline")] });
    await render(undefined, undefined, true);
    expect(links()[0]?.getAttribute("draggable")).toBe("false");
    await menu("Timeline");
    expect(document.querySelector('[role="menu"]')).toBeNull();
    expect(host.querySelector('a[aria-label="New Shelf"]')).not.toBeNull();
});

it("moves a Shelf before a later one and after an earlier one", () => {
    expect(movedOrder(["a", "b", "c"], "c", "a")).toEqual(["c", "a", "b"]);
    expect(movedOrder(["a", "b", "c"], "a", "c")).toEqual(["b", "c", "a"]);
    expect(movedOrder(["a", "b", "c"], "b", "b")).toEqual(["a", "b", "c"]);
});
