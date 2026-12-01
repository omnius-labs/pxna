// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { type Shelf, shelvesQuery } from "../library/shelves";
import { timelineMonthsQuery } from "../library/timeline";
import { stubMatchMedia } from "../testing/preferences";
import { ShelfList } from "./ShelfList";
import { ShelfMonths, type ShelfMonthsProps } from "./ShelfMonths";

vi.mock("@tanstack/react-router", () => ({ useNavigate: () => vi.fn() }));

const source = {
    scope: { starts: [{ libraryId: "photos", path: "/" }], recursive: true },
    filter: { kinds: ["image" as const] },
};
const shelf = (id: string, name: string): Shelf => ({
    id,
    name,
    type: "timeline",
    scope: source.scope,
    filter: source.filter,
    display: {},
});

const host = document.createElement("div");
const root = createRoot(host);
let client: QueryClient;
let restore: () => void = () => {};

beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    document.body.append(host);
    restore = stubMatchMedia(false);
    client = new QueryClient();
    client.setQueryData(timelineMonthsQuery(source).queryKey, [
        { month: "2025-02", count: 3 },
        { month: "2025-01", count: 2 },
        { month: "2024-12", count: 5 },
    ]);
    client.setQueryData(shelvesQuery.queryKey, { shelves: [shelf("t", "Timeline"), shelf("b", "Books")] });
});
afterEach(async () => {
    await act(async () => root.render(null));
    client.clear();
    host.remove();
    restore();
});

const props = (patch: Partial<ShelfMonthsProps> = {}): ShelfMonthsProps => ({
    source,
    activeMonth: undefined,
    onSelectMonth: vi.fn(),
    monthHref: (month) => `/shelves/t?month=${month}`,
    ...patch,
});
async function render(node: React.ReactNode) {
    await act(async () => root.render(<QueryClientProvider client={client}>{node}</QueryClientProvider>));
}

it("opens the newest year at first, with the counts, and the year of the month being viewed when it moves", async () => {
    await render(<ShelfMonths {...props()} />);
    const years = () =>
        [...host.querySelectorAll("button[aria-expanded]")].map((row) => [
            row.textContent,
            row.getAttribute("aria-expanded"),
        ]);
    expect(years()).toEqual([
        ["▾20255", "true"],
        ["▸20245", "false"],
    ]);
    expect(host.querySelectorAll("a[title]")).toHaveLength(2);
    await render(<ShelfMonths {...props({ activeMonth: "2024-12" })} />);
    expect(host.querySelectorAll("a[title]")).toHaveLength(3);
    expect(host.querySelector('a[aria-current="true"]')?.getAttribute("href")).toBe("/shelves/t?month=2024-12");
});

it("calls back with the month pressed", async () => {
    const onSelectMonth = vi.fn();
    await render(<ShelfMonths {...props({ onSelectMonth })} />);
    const month = host.querySelector('a[href="/shelves/t?month=2025-01"]')!;
    await act(async () => month.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, button: 0 })));
    expect(onSelectMonth).toHaveBeenCalledWith("2025-01");
});

it("puts the years and months under the open Shelf, or under the row Search of an open Unsaved Shelf", async () => {
    await render(<ShelfList currentId="t" months={props()} />);
    const items = [...host.querySelectorAll("section[aria-label=Shelves] > ul > li")];
    expect(items[0]?.querySelector("[aria-label='Years and months']")).not.toBeNull();
    expect(items[1]?.querySelector("[aria-label='Years and months']")).toBeNull();
    await render(<ShelfList unsaved months={props()} />);
    const search = host.querySelector('section[aria-label=Shelves] p[aria-current="page"]');
    expect(search?.textContent).toBe("Search");
    expect(search?.parentElement?.querySelector("[aria-label='Years and months']")).not.toBeNull();
});
