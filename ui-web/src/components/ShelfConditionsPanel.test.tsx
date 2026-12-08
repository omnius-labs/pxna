// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { librariesQuery } from "../library/queries";
import { tagVocabularyQuery } from "../library/ratingTags";
import type { ShelfConditions } from "../location";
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
const onTypeChange = vi.fn();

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
    onTypeChange.mockReset();
    window.localStorage.clear();
});
afterEach(async () => {
    vi.useRealTimers();
    await act(async () => root.render(null));
    client.clear();
    host.remove();
});

async function renderPanel(
    conditions: ShelfConditions,
    unfold = false,
    extra?: { actions?: ReactNode; type?: "normal" | "timeline" },
) {
    await act(async () =>
        root.render(
            <QueryClientProvider client={client}>
                <ShelfConditionsPanel
                    conditions={conditions}
                    onChange={onChange}
                    type={extra?.type ?? "normal"}
                    onTypeChange={onTypeChange}
                    unfold={unfold}
                    {...(extra?.actions === undefined ? {} : { actions: extra.actions })}
                />
            </QueryClientProvider>,
        ),
    );
}
const click = (element: Element | null | undefined) => act(async () => (element as HTMLElement).click());
const byId = (id: string) => document.getElementById(id);
const radio = (text: string) =>
    [...document.querySelectorAll("label")].find((label) => label.textContent === text)?.querySelector("input");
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

it("groups the conditions and reports each change without subfolders, archives, or name terms", async () => {
    const base: ShelfConditions = { tags: ["trip"] };
    await renderPanel(base);
    const text = host.querySelector("section")!.textContent!;
    const order = ["Type", "Target", "Locations", "Exclusion patterns", "Narrowing", "Kinds", "Rating", "Tags"];
    expect(order.map((label) => text.indexOf(label))).toEqual(
        [...order.map((label) => text.indexOf(label))].sort((a, b) => a - b),
    );
    expect(host.querySelector('input[type="search"]')).toBeNull();
    expect(host.querySelector("#shelf-panel-flat")).toBeNull();
    expect(host.querySelector("#shelf-panel-archives")).toBeNull();
    await click(radio("Unrated"));
    expect(onChange).toHaveBeenLastCalledWith({ ...base, rating: "none" });
    // The tags are a button that opens the words in a popover.
    await click(host.querySelector('button[aria-label="Tags: trip"]'));
    await click(byId("shelf-panel-tag-sea"));
    expect(onChange).toHaveBeenLastCalledWith({ ...base, tags: ["trip", "sea"] });
    await click(byId("shelf-panel-tag-trip"));
    expect(onChange).toHaveBeenLastCalledWith({ ...base, tags: [] });
    await click(byId("shelf-panel-kind-video"));
    expect(onChange).toHaveBeenLastCalledWith({ ...base, kinds: ["video"] });
});

const add = (label: string) => host.querySelector(`button[aria-label="${label}: Add…"]`);
const remove = (place: string) => host.querySelector(`button[aria-label="Remove ${place}"]`);

it("lists the locations with × and chooses more from the tree of every Library, and no location means every Library", async () => {
    await renderPanel({ tags: [] });
    expect(host.textContent).toContain("Every Library");
    await click(add("Locations"));
    await click(document.querySelector('[data-place="photos:/a"]'));
    expect(onChange).toHaveBeenLastCalledWith({ tags: [], locations: [{ libraryId: "photos", path: "/a" }] });

    const two: ShelfConditions = {
        tags: [],
        locations: [
            { libraryId: "photos", path: "/a" },
            { libraryId: "videos", path: "/" },
        ],
    };
    await act(async () => root.render(null));
    await renderPanel(two);
    expect(host.textContent).toContain("Photos/a");
    expect(host.textContent).toContain("Videos");
    await click(add("Locations"));
    expect(document.querySelector('[data-place="photos:/a"]')?.getAttribute("aria-pressed")).toBe("true");
    await click(document.querySelector('[data-place="photos:/a"]'));
    expect(onChange).toHaveBeenLastCalledWith({ tags: [], locations: [{ libraryId: "videos", path: "/" }] });
    await click(remove("Photos/a"));
    expect(onChange).toHaveBeenLastCalledWith({ tags: [], locations: [{ libraryId: "videos", path: "/" }] });

    await act(async () => root.render(null));
    await renderPanel({ tags: [], locations: [{ libraryId: "photos", path: "/a" }] });
    await click(remove("Photos/a"));
    expect(onChange).toHaveBeenLastCalledWith({ tags: [], locations: undefined });
});

it("adds, edits, and removes exclusion patterns", async () => {
    await renderPanel({ tags: [] });
    expect(host.textContent).toContain("Exclusion patterns");
    const addPattern = host.querySelector<HTMLButtonElement>('button[aria-label="Exclusion patterns: Add…"]')!;
    const input = host.querySelector<HTMLInputElement>('input[aria-label="Exclusion pattern"]')!;
    await act(async () => {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "**/cache/**");
        input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await click(addPattern);
    expect(onChange).toHaveBeenLastCalledWith({ tags: [], excludePatterns: ["**/cache/**"] });

    await act(async () => root.render(null));
    await renderPanel({ tags: [], excludePatterns: ["**/cache/**", "**/._*"] });
    const patterns = host.querySelectorAll<HTMLInputElement>('ul input[aria-label="Exclusion pattern"]');
    await act(async () => {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(patterns[0], "**/old/**");
        patterns[0]!.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(onChange).toHaveBeenLastCalledWith({ tags: [], excludePatterns: ["**/old/**", "**/._*"] });
    await click(host.querySelector('button[aria-label="Remove **/cache/**"]'));
    expect(onChange).toHaveBeenLastCalledWith({ tags: [], excludePatterns: ["**/._*"] });
});

it("keeps a pattern row while it is cleared to retype it", async () => {
    await renderPanel({ tags: [], excludePatterns: ["**/old/**"] });
    const set = async (input: HTMLInputElement, value: string) =>
        act(async () => {
            Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
            input.dispatchEvent(new Event("input", { bubbles: true }));
        });
    let input = host.querySelector<HTMLInputElement>('ul input[aria-label="Exclusion pattern"]')!;
    await set(input, "");
    expect(onChange).not.toHaveBeenCalled();
    expect(host.querySelectorAll('ul input[aria-label="Exclusion pattern"]')).toHaveLength(1);
    input = host.querySelector<HTMLInputElement>('ul input[aria-label="Exclusion pattern"]')!;
    await set(input, "**/new/**");
    expect(onChange).toHaveBeenLastCalledWith({ tags: [], excludePatterns: ["**/new/**"] });
});

it("shows the Shelf type first and reports its change", async () => {
    await renderPanel({ tags: [] });
    const group = host.querySelector('[role="radiogroup"][aria-label="Type"]');
    expect(group?.textContent).toContain("Normal");
    expect(group?.textContent).toContain("Timeline");
    expect(host.querySelector<HTMLElement>('[role="radio"][value="normal"]')?.getAttribute("aria-checked")).toBe(
        "true",
    );
    await click(host.querySelector('[role="radio"][value="timeline"]'));
    expect(onTypeChange).toHaveBeenLastCalledWith("timeline");
    expect(onChange).not.toHaveBeenCalled();
    await renderPanel({ tags: [] }, false, { type: "timeline" });
    expect(host.querySelector<HTMLElement>('[role="radio"][value="timeline"]')?.getAttribute("aria-checked")).toBe(
        "true",
    );
    await click(host.querySelector('[role="radio"][value="normal"]'));
    expect(onTypeChange).toHaveBeenLastCalledWith("normal");
});

it("folds into its heading, and keeps whether it is folded per device", async () => {
    await renderPanel({ tags: [] });
    expect(heading()?.getAttribute("aria-expanded")).toBe("true");
    expect(host.querySelector('input[aria-label="Exclusion pattern"]')).not.toBeNull();
    await click(heading());
    expect(heading()?.getAttribute("aria-expanded")).toBe("false");
    expect(host.querySelector('input[aria-label="Exclusion pattern"]')).toBeNull();
    expect(handle()).toBeNull();
    expect(window.localStorage.getItem("pxna.conditionsFolded")).toBe("true");

    // Drawing it again, as a reload does, keeps it folded.
    await act(async () => root.render(null));
    await renderPanel({ tags: [] });
    expect(heading()?.getAttribute("aria-expanded")).toBe("false");
    await click(heading());
    expect(host.querySelector('input[aria-label="Exclusion pattern"]')).not.toBeNull();
    expect(window.localStorage.getItem("pxna.conditionsFolded")).toBe("false");
});

it("leaves / to the search bar and keeps the panel folded", async () => {
    window.localStorage.setItem("pxna.conditionsFolded", "true");
    await renderPanel({ tags: [] });
    await act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "/", bubbles: true }));
    });
    expect(host.querySelector('input[type="search"]')).toBeNull();
    expect(heading()?.getAttribute("aria-expanded")).toBe("false");
});

it("starts unfolded when conditions are to be entered, even if it was folded", async () => {
    window.localStorage.setItem("pxna.conditionsFolded", "true");
    await renderPanel({ tags: [] }, true);
    expect(heading()?.getAttribute("aria-expanded")).toBe("true");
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

it("offers only images and videos among the kinds in a timeline Shelf", async () => {
    await renderPanel({ tags: [], kinds: ["image"] }, false, { type: "timeline" });
    const disabled = (kind: string) => byId(`shelf-panel-kind-${kind}`)?.hasAttribute("disabled");
    expect(["folder", "archive", "image", "video", "other"].map(disabled)).toEqual([true, true, false, false, true]);
});

it("puts the label of the kinds, the rating, and the tags on a line of its own, above their choices", async () => {
    await renderPanel({ tags: [] });
    for (const selector of ["fieldset[aria-label=Kinds]", "[role=radiogroup][aria-label=Rating]"]) {
        const field = host.querySelector<HTMLElement>(selector);
        expect(field?.classList, selector).toContain("flex-col");
        const label = [...(field?.children ?? [])].find((child) => child.tagName === "SPAN");
        const choices = label?.nextElementSibling;
        expect(choices?.classList, selector).toContain("flex-wrap");
        expect(choices?.querySelector("input, button[role=checkbox]"), selector).not.toBeNull();
        expect(label?.querySelector("input, button"), selector).toBeNull();
    }
    // The tags are one button under their label, whatever the number of words; the words are in its popover.
    const tags = host.querySelector<HTMLButtonElement>('button[aria-label="Tags: Any"]');
    expect(tags?.previousElementSibling?.textContent).toBe("Tags");
    expect(tags?.parentElement?.classList).toContain("flex-col");
    expect(host.querySelector("#shelf-panel-tag-sea")).toBeNull();
    await click(tags);
    expect(byId("shelf-panel-tag-sea")).not.toBeNull();
    expect(byId("shelf-panel-tag-trip")).not.toBeNull();
});

it("shows that there are no tags instead of a button while the user has created none", async () => {
    client.setQueryData(tagVocabularyQuery.queryKey, []);
    await renderPanel({ tags: [] });
    expect(host.querySelector('button[aria-label^="Tags:"]')).toBeNull();
    expect(host.textContent).toContain("There are no tags.");
});

it("does not act on the Enter that confirms text composition, and cancels its default", async () => {
    await renderPanel({ tags: [], excludePatterns: ["**/old/**"] });
    const setValue = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
    const set = async (input: HTMLInputElement, value: string) =>
        act(async () => {
            setValue?.call(input, value);
            input.dispatchEvent(new Event("input", { bubbles: true }));
        });
    const field = (selector: string) => {
        const input = host.querySelector<HTMLInputElement>(selector);
        if (input === null) throw new Error(`no ${selector}`);
        return input;
    };
    // Browsers mark the confirming Enter with `isComposing`, or only with `keyCode` 229.
    const enter = async (input: HTMLInputElement, init: KeyboardEventInit = {}) => {
        let notCanceled = true;
        await act(async () => {
            notCanceled = input.dispatchEvent(
                new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true, ...init }),
            );
        });
        return !notCanceled;
    };
    const add = field('input[aria-label="Exclusion pattern"]:not(ul input)');
    await set(add, "**/かな/**");
    expect(await enter(add, { isComposing: true })).toBe(true);
    expect(await enter(add, { keyCode: 229 })).toBe(true);
    expect(onChange).not.toHaveBeenCalled();
    expect(await enter(add)).toBe(true);
    expect(onChange).toHaveBeenLastCalledWith({ tags: [], excludePatterns: ["**/old/**", "**/かな/**"] });

    onChange.mockReset();
    const row = field('ul input[aria-label="Exclusion pattern"]');
    await set(row, "");
    expect(await enter(row, { isComposing: true })).toBe(true);
    expect(await enter(row, { keyCode: 229 })).toBe(true);
    expect(onChange).not.toHaveBeenCalled();
    expect(await enter(row)).toBe(true);
    expect(onChange).toHaveBeenLastCalledWith({ tags: [], excludePatterns: undefined });
});
