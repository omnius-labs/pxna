// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { librariesQuery } from "../library/queries";
import { tagVocabularyQuery } from "../library/ratingTags";
import type { UnsavedShelfLocation } from "../location";
import { ShelfConditionsPanel } from "./ShelfConditionsPanel";
import type { TreeChecks } from "./Tree";

// The tree of every Library is checked by its own tests; here it only offers two places to toggle.
vi.mock("./Tree", () => ({
    Tree: ({ checks }: { checks: TreeChecks }) => (
        <>
            {[
                ["photos", "/a"],
                ["videos", "/"],
            ].map(([libraryId, path]) => (
                <button
                    key={`${libraryId}:${path}`}
                    type="button"
                    data-place={`${libraryId}:${path}`}
                    aria-pressed={checks.isChecked(libraryId!, path!)}
                    onClick={() => checks.onToggle(libraryId!, path!, !checks.isChecked(libraryId!, path!))}
                >
                    {libraryId}
                    {path}
                </button>
            ))}
        </>
    ),
}));

const host = document.createElement("div");
const root = createRoot(host);
let client: QueryClient;
const onChange = vi.fn();

beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    document.body.append(host);
    client = new QueryClient();
    client.setQueryData(librariesQuery.queryKey, [
        { id: "photos", name: "Photos", readonly: false },
        { id: "videos", name: "Videos", readonly: false },
    ]);
    client.setQueryData(tagVocabularyQuery.queryKey, ["sea", "trip"]);
    onChange.mockReset();
    window.localStorage.clear();
});
afterEach(async () => {
    vi.useRealTimers();
    await act(async () => root.render(null));
    client.clear();
    host.remove();
});

async function renderPanel(
    conditions: UnsavedShelfLocation,
    unfold = false,
    extra?: { actions?: ReactNode; timeline?: boolean },
) {
    await act(async () =>
        root.render(
            <QueryClientProvider client={client}>
                <ShelfConditionsPanel conditions={conditions} onChange={onChange} unfold={unfold} {...extra} />
            </QueryClientProvider>,
        ),
    );
}
const click = (element: Element | null | undefined) => act(async () => (element as HTMLElement).click());
const byId = (id: string) => document.getElementById(id);
const radio = (text: string) =>
    [...document.querySelectorAll("label")].find((label) => label.textContent === text)?.querySelector("input");
const type = async (value: string) => {
    const input = host.querySelector<HTMLInputElement>('input[type="search"]')!;
    await act(async () => {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
        input.dispatchEvent(new Event("input", { bubbles: true }));
    });
};
const heading = () => host.querySelector<HTMLButtonElement>("section[aria-label=Conditions] h2 button");
const handle = () => host.querySelector<HTMLElement>("[role=separator]");
const body = () => host.querySelector<HTMLElement>("section[aria-label=Conditions] > div:last-child");
const drag = async (from: number, to: number) => {
    const fire = (type: string, clientY: number) =>
        act(async () => handle()!.dispatchEvent(new MouseEvent(type, { bubbles: true, clientY })));
    await fire("pointerdown", from);
    await fire("pointermove", to);
    await fire("pointerup", to);
};
const press = (key: string) =>
    act(async () => handle()!.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true })));

it("lines up the conditions from the top and reports each change", async () => {
    const base: UnsavedShelfLocation = { query: "cat", tags: ["trip"] };
    await renderPanel(base);
    const text = host.querySelector("section")!.textContent!;
    const order = ["Every Library", "Include subfolders", "Also look inside archives", "Rating", "Tags", "Kinds"];
    expect(order.map((label) => text.indexOf(label))).toEqual(
        [...order.map((label) => text.indexOf(label))].sort((a, b) => a - b),
    );
    expect(host.querySelector('input[type="search"]')).not.toBeNull();
    // Subfolders are included until `flat` is set, so the checkbox starts checked and turning it off sets `flat`.
    expect(byId("shelf-panel-flat")?.getAttribute("aria-checked")).toBe("true");
    await click(byId("shelf-panel-flat"));
    expect(onChange).toHaveBeenLastCalledWith({ ...base, flat: true });
    await renderPanel({ ...base, flat: true });
    expect(byId("shelf-panel-flat")?.getAttribute("aria-checked")).toBe("false");
    await click(byId("shelf-panel-flat"));
    expect(onChange).toHaveBeenLastCalledWith({ ...base, flat: undefined });
    await click(byId("shelf-panel-archives"));
    expect(onChange).toHaveBeenLastCalledWith({ ...base, flat: true, archives: true });
    await click(radio("Unrated"));
    expect(onChange).toHaveBeenLastCalledWith({ ...base, flat: true, rating: "none" });
    await click(byId("shelf-panel-tag-sea"));
    expect(onChange).toHaveBeenLastCalledWith({ ...base, flat: true, tags: ["trip", "sea"] });
    await click(byId("shelf-panel-tag-trip"));
    expect(onChange).toHaveBeenLastCalledWith({ ...base, flat: true, tags: [] });
    await click(byId("shelf-panel-kind-video"));
    expect(onChange).toHaveBeenLastCalledWith({ ...base, flat: true, kinds: ["video"] });
});

it("chooses starts in several Libraries from the tree, and no checked start means every Library", async () => {
    await renderPanel({ tags: [] });
    await click(host.querySelector('button[aria-label="Choose the starts"]'));
    await click(document.querySelector('[data-place="photos:/a"]'));
    expect(onChange).toHaveBeenLastCalledWith({ tags: [], starts: [{ libraryId: "photos", path: "/a" }] });

    const two: UnsavedShelfLocation = { tags: [], starts: [{ libraryId: "photos", path: "/a" }] };
    await act(async () => root.render(null));
    await renderPanel(two);
    await click(host.querySelector('button[aria-label="Choose the starts"]'));
    expect(document.querySelector('[data-place="photos:/a"]')?.getAttribute("aria-pressed")).toBe("true");
    await click(document.querySelector('[data-place="videos:/"]'));
    expect(onChange).toHaveBeenLastCalledWith({
        tags: [],
        starts: [
            { libraryId: "photos", path: "/a" },
            { libraryId: "videos", path: "/" },
        ],
    });
    await click(document.querySelector('[data-place="photos:/a"]'));
    expect(onChange).toHaveBeenLastCalledWith({ tags: [], starts: undefined });
    await click([...document.querySelectorAll("button")].find((button) => button.textContent === "Every Library"));
    expect(onChange).toHaveBeenLastCalledWith({ tags: [], starts: undefined });
});

it("puts the name terms into the conditions when input stops for 300 ms", async () => {
    vi.useFakeTimers();
    await renderPanel({ tags: [] });
    await type("cat");
    await act(async () => vi.advanceTimersByTime(299));
    expect(onChange).not.toHaveBeenCalled();
    await act(async () => vi.advanceTimersByTime(1));
    expect(onChange).toHaveBeenLastCalledWith({ tags: [], query: "cat" });
});

it("folds into its heading, and keeps whether it is folded per device", async () => {
    await renderPanel({ tags: [] });
    expect(heading()?.getAttribute("aria-expanded")).toBe("true");
    expect(host.querySelector('input[type="search"]')).not.toBeNull();
    await click(heading());
    expect(heading()?.getAttribute("aria-expanded")).toBe("false");
    expect(host.querySelector('input[type="search"]')).toBeNull();
    expect(handle()).toBeNull();
    expect(window.localStorage.getItem("pxna.conditionsFolded")).toBe("true");

    // Drawing it again, as a reload does, keeps it folded.
    await act(async () => root.render(null));
    await renderPanel({ tags: [] });
    expect(heading()?.getAttribute("aria-expanded")).toBe("false");
    await click(heading());
    expect(host.querySelector('input[type="search"]')).not.toBeNull();
    expect(window.localStorage.getItem("pxna.conditionsFolded")).toBe("false");
});

it("unfolds and focuses the name terms when / is pressed", async () => {
    window.localStorage.setItem("pxna.conditionsFolded", "true");
    await renderPanel({ query: "cat", tags: [] });
    expect(host.querySelector('input[type="search"]')).toBeNull();
    await act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "/", bubbles: true }));
    });
    expect(document.activeElement).toBe(host.querySelector('input[type="search"]'));
});

it("starts unfolded with the terms focused when conditions are to be entered, even if it was folded", async () => {
    window.localStorage.setItem("pxna.conditionsFolded", "true");
    await renderPanel({ tags: [] }, true);
    expect(document.activeElement).toBe(host.querySelector('input[type="search"]'));
    // The saved choice is not overwritten by this.
    expect(window.localStorage.getItem("pxna.conditionsFolded")).toBe("true");
});

it("changes its height by dragging the handle up and by the up and down keys, and saves it per device", async () => {
    await renderPanel({ tags: [] });
    expect(body()?.style.height).toBe("280px");
    expect(handle()?.getAttribute("aria-label")).toBe("Conditions panel height");
    expect(handle()?.getAttribute("aria-orientation")).toBe("horizontal");
    await drag(500, 450);
    expect(body()?.style.height).toBe("330px");
    expect(window.localStorage.getItem("pxna.conditionsHeight")).toBe("330");
    await press("ArrowDown");
    expect(body()?.style.height).toBe("314px");
    await press("ArrowUp");
    await press("ArrowUp");
    expect(body()?.style.height).toBe("346px");
    expect(window.localStorage.getItem("pxna.conditionsHeight")).toBe("346");
    await drag(500, -5000);
    expect(body()?.style.height).toBe("640px");
    await drag(500, 5000);
    expect(body()?.style.height).toBe("96px");

    await act(async () => root.render(null));
    await renderPanel({ tags: [] });
    expect(body()?.style.height).toBe("96px");
});

it("ends with the save controls of the open Shelf", async () => {
    await renderPanel({ tags: [] }, false, { actions: <button type="button">Save as Shelf</button> });
    const section = host.querySelector("section")!;
    expect(section.lastElementChild?.lastElementChild?.textContent).toBe("Save as Shelf");
});

it("offers only images and videos among the kinds while the timeline Layout is chosen", async () => {
    await renderPanel({ tags: [], kinds: ["image"] }, false, { timeline: true });
    const disabled = (kind: string) => byId(`shelf-panel-kind-${kind}`)?.hasAttribute("disabled");
    expect(["folder", "archive", "image", "video", "other"].map(disabled)).toEqual([true, true, false, false, true]);
});
