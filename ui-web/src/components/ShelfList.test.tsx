// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { type Shelf, shelvesQuery } from "../library/shelves";
import { ShelfList } from "./ShelfList";

const navigate = vi.hoisted(() => vi.fn());
vi.mock("@tanstack/react-router", () => ({ useNavigate: () => navigate }));

const shelf = (id: string, name: string): Shelf => ({
    id,
    name,
    scope: { starts: [{ libraryId: "photos", path: "/" }] },
    filter: {},
    display: {},
});

const host = document.createElement("div");
const root = createRoot(host);
let client: QueryClient;

beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    document.body.append(host);
    client = new QueryClient();
    navigate.mockReset();
});
afterEach(async () => {
    await act(async () => root.render(null));
    client.clear();
    host.remove();
});

async function render(currentId?: string, onOpen?: () => void) {
    await act(async () =>
        root.render(
            <QueryClientProvider client={client}>
                <ShelfList currentId={currentId} onOpen={onOpen} />
            </QueryClientProvider>,
        ),
    );
}
const links = () => [...host.querySelectorAll("a")];

it("lists the Shelves in the order the daemon returns them under the heading Shelf, highlighting the open one", async () => {
    client.setQueryData(shelvesQuery.queryKey, [shelf("t", "Timeline"), shelf("b", "Books"), shelf("a", "Albums")]);
    await render("b");
    expect(host.querySelector("h2")?.textContent).toBe("Shelf");
    expect(links().map((link) => link.textContent)).toEqual(["Timeline", "Books", "Albums"]);
    expect(links().map((link) => link.getAttribute("href"))).toEqual(["/shelves/t", "/shelves/b", "/shelves/a"]);
    expect(
        links()
            .filter((link) => link.getAttribute("aria-current") === "page")
            .map((link) => link.textContent),
    ).toEqual(["Books"]);
});

it("opens a Shelf with its URL and tells the drawer to close", async () => {
    client.setQueryData(shelvesQuery.queryKey, [shelf("t", "Timeline")]);
    const onOpen = vi.fn();
    await render(undefined, onOpen);
    await act(async () =>
        links()[0]!.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, button: 0 })),
    );
    expect(navigate).toHaveBeenCalledWith({ href: "/shelves/t" });
    expect(onOpen).toHaveBeenCalledTimes(1);
});

it("says so when there is no Shelf", async () => {
    client.setQueryData(shelvesQuery.queryKey, []);
    await render();
    expect(host.textContent).toContain("There are no Shelves.");
});
