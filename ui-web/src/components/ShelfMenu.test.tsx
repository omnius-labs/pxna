// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ERROR_TOAST } from "../library/notify";
import { librariesQuery } from "../library/queries";
import { type Shelf, type ShelfList, shelvesQuery } from "../library/shelves";
import { stubResizeObserver } from "../testing/preferences";
import { AddToShelfSubmenu, NewShelfDialogHost } from "./ShelfMenu";
import { ContextMenu, ContextMenuContent, ContextMenuTrigger } from "./ui/context-menu";

const { api, toast, navigate } = vi.hoisted(() => ({
    navigate: vi.fn(),
    api: { POST: vi.fn(), PUT: vi.fn() },
    toast: { error: vi.fn(), success: vi.fn(), info: vi.fn() },
}));
vi.mock("@tanstack/react-router", () => ({ useNavigate: () => navigate }));
vi.mock("../api/client", async (original) => ({
    ...(await original<typeof import("../api/client")>()),
    api,
}));
vi.mock("sonner", () => ({ toast }));

const books: Shelf = {
    id: "b",
    name: "Books",
    type: "normal",
    scope: { locations: [{ libraryId: "photos", path: "/books" }], excludePatterns: [] },
    filter: { kinds: ["archive"] },
    display: {},
};
const ok = (data: unknown, status = 200) => ({ data, response: new Response(null, { status }) });
const failed = () => ({ error: { code: "InvalidRequest" }, response: new Response(null, { status: 400 }) });

const host = document.createElement("div");
const root = createRoot(host);
let client: QueryClient;
let restoreObserver: () => void = () => {};

beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    document.body.append(host);
    restoreObserver = stubResizeObserver();
    client = new QueryClient();
    client.setQueryData(shelvesQuery.queryKey, { shelves: [books] });
    client.setQueryData(librariesQuery.queryKey, [{ id: "photos", name: "Photos", readonly: false }]);
    navigate.mockReset();
    api.POST.mockReset();
    api.PUT.mockReset();
    for (const fn of Object.values(toast)) fn.mockReset();
});
afterEach(async () => {
    await act(async () => root.render(null));
    client.clear();
    host.remove();
    restoreObserver();
});

async function open(location = { libraryId: "photos", path: "/comics" }) {
    await act(async () =>
        root.render(
            <QueryClientProvider client={client}>
                <ContextMenu>
                    <ContextMenuTrigger asChild>
                        <span data-target>folder</span>
                    </ContextMenuTrigger>
                    <ContextMenuContent>
                        <AddToShelfSubmenu location={location} />
                    </ContextMenuContent>
                </ContextMenu>
                <NewShelfDialogHost />
            </QueryClientProvider>,
        ),
    );
    await act(async () =>
        host.querySelector("[data-target]")!.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, button: 2 })),
    );
    const trigger = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find(
        (item) => item.textContent === "Add to Shelf…",
    )!;
    await act(async () => {
        trigger.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
    });
}
const items = () =>
    [...document.querySelectorAll<HTMLElement>('[role="menu"] [role="menuitem"]')].map((item) => item.textContent);
const choose = (label: string) =>
    act(async () =>
        [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')]
            .find((item) => item.textContent === label)!
            .click(),
    );

it("lists the Shelves and ends with New Shelf…", async () => {
    await open();
    expect(items()).toEqual(["Add to Shelf…", "Books", "New Shelf…"]);
});

it("adds the folder as the last location of the chosen Shelf, replacing it whole", async () => {
    const saved = {
        ...books,
        scope: { ...books.scope, locations: [...books.scope.locations, { libraryId: "photos", path: "/comics" }] },
    };
    api.PUT.mockResolvedValue(ok(saved));
    await open();
    await choose("Books");
    expect(api.PUT).toHaveBeenCalledWith("/shelves/{shelfId}", {
        params: { path: { shelfId: "b" } },
        body: { name: "Books", type: "normal", scope: saved.scope, filter: books.filter, display: {} },
    });
    expect(client.getQueryData<ShelfList>(shelvesQuery.queryKey)?.shelves[0]?.scope.locations).toHaveLength(2);
    expect(toast.success).toHaveBeenCalledWith("Added to “Books”.");
});

it("sends nothing for a location the Shelf already has, and shows a toast when adding fails", async () => {
    await open({ libraryId: "photos", path: "/books" });
    await choose("Books");
    expect(api.PUT).not.toHaveBeenCalled();
    expect(toast.info).toHaveBeenCalledWith("“Books” already has this folder.");
    await act(async () => root.render(null));
    api.PUT.mockResolvedValue(failed());
    await open();
    await choose("Books");
    expect(toast.error).toHaveBeenCalledWith("Could not add to the Shelf.", ERROR_TOAST);
    expect(client.getQueryData<ShelfList>(shelvesQuery.queryKey)?.shelves[0]).toEqual(books);
});

it("asks for a name and a type, and creates a Shelf whose only location is the folder, from New Shelf…", async () => {
    const created: Shelf = { ...books, id: "c", name: "Comics" };
    api.POST.mockResolvedValueOnce(failed()).mockResolvedValueOnce(ok(created, 201));
    await open();
    await choose("New Shelf…");
    const input = document.querySelector<HTMLInputElement>('[role=dialog] input[aria-label="Name"]')!;
    await act(async () => {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "Comics");
        input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    const save = () =>
        [...document.querySelectorAll<HTMLButtonElement>("[role=dialog] button")].find(
            (button) => button.textContent === "Create",
        )!;
    await act(async () => save().click());
    expect(toast.error).toHaveBeenCalledWith("Could not create the Shelf.", ERROR_TOAST);
    expect(document.querySelector("[role=dialog]")).not.toBeNull();
    await act(async () => save().click());
    expect(api.POST).toHaveBeenLastCalledWith("/shelves", {
        body: {
            name: "Comics",
            type: "normal",
            scope: {
                locations: [{ libraryId: "photos", path: "/comics" }],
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
    expect(client.getQueryData<ShelfList>(shelvesQuery.queryKey)?.shelves.map((shelf) => shelf.id)).toEqual(["b", "c"]);
    expect(navigate).toHaveBeenCalledWith({ href: "/shelves/c" });
    expect(document.querySelector("[role=dialog]")).toBeNull();
});
