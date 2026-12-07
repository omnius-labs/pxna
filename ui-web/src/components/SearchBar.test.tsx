// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { tagVocabularyQuery } from "../library/ratingTags";
import type { SearchOffer } from "../library/shelves";
import type { SearchConditions, SearchPlace } from "../location";
import { SearchBar } from "./SearchBar";

const host = document.createElement("div");
const root = createRoot(host);
let client: QueryClient;
const onChange = vi.fn();

beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    document.body.append(host);
    client = new QueryClient();
    client.setQueryData(tagVocabularyQuery.queryKey, ["Sea", "seaside", "trip", "town"]);
    onChange.mockReset();
});
afterEach(async () => {
    await act(async () => root.render(null));
    client.clear();
    host.remove();
});

async function renderBar(
    search: SearchConditions | undefined,
    place: SearchPlace = "folder",
    offer?: SearchOffer,
    narrow = false,
) {
    await act(async () =>
        root.render(
            <QueryClientProvider client={client}>
                <SearchBar
                    search={search}
                    onChange={onChange}
                    onClose={() => {}}
                    place={place}
                    {...(offer === undefined ? {} : { offer })}
                    focusRequest={0}
                    narrow={narrow}
                />
            </QueryClientProvider>,
        ),
    );
}

const buttons = () => [...host.querySelectorAll<HTMLButtonElement>("section[aria-label=Search] button[aria-haspopup]")];
const button = (label: string) => {
    const found = buttons().find((candidate) => candidate.textContent?.startsWith(label));
    if (found === undefined) throw new Error(`No condition button starts with ${label}`);
    return found;
};
const open = (label: string) => act(async () => button(label).click());
const popover = () => document.querySelector<HTMLElement>("[data-slot=popover-content]");
const shownTags = () =>
    [...(popover()?.querySelectorAll("fieldset[aria-label=Tags] label") ?? [])].map((label) => label.textContent);
const typeMatch = async (value: string) => {
    const input = popover()?.querySelector<HTMLInputElement>('input[aria-label="Filter tags"]');
    if (!input) throw new Error("No field filters the tags");
    await act(async () => {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(input, value);
        input.dispatchEvent(new Event("input", { bubbles: true }));
    });
};
const clear = () =>
    [...(popover()?.querySelectorAll("button") ?? [])].find((candidate) => candidate.textContent === "Clear");

it("shows each condition as a button with its value, filled while it is in effect", async () => {
    await renderBar({ rating: "good", tags: ["Sea", "trip", "town"], kinds: ["video", "image"] });
    expect(buttons().map((candidate) => candidate.textContent)).toEqual([
        // The kinds are named in their usual order, whatever order the URL has.
        "Kinds Image, Video",
        "Rating Good",
        "Tags Sea, trip +1",
        "Scope Default",
    ]);
    expect(button("Rating").className).toContain("bg-primary");
    expect(button("Tags").className).toContain("bg-primary");
    expect(button("Kinds").className).toContain("bg-primary");
    expect(button("Scope").className).not.toContain("bg-primary");
    // The choices are in the popovers, not in the bar.
    expect(host.querySelector("input[type=radio], [role=checkbox]")).toBeNull();
});

it("shows nothing in effect when the bar is open with no condition", async () => {
    await renderBar(undefined);
    expect(buttons().map((candidate) => candidate.textContent)).toEqual([
        "Kinds All",
        "Rating All",
        "Tags Any",
        "Scope Default",
    ]);
    expect(buttons().some((candidate) => candidate.className.includes("bg-primary"))).toBe(false);
});

it("keeps the close button out of the area that wraps, so it stays at the right end of the first line", async () => {
    await renderBar({ tags: [] });
    const close = host.querySelector<HTMLElement>('[aria-label="Close search"]');
    const wrapping = host.querySelector<HTMLElement>("section[aria-label=Search] > .flex-wrap");
    expect(wrapping?.contains(buttons()[0] ?? null)).toBe(true);
    expect(wrapping?.contains(close)).toBe(false);
    expect(close?.parentElement).toBe(host.querySelector("section[aria-label=Search]"));
});

it("filters the tag words by what is typed, ignoring case, and clears the chosen words", async () => {
    await renderBar({ tags: ["trip"] });
    await open("Tags");
    expect(shownTags()).toEqual(["Sea", "seaside", "trip", "town"]);
    await typeMatch("SEA");
    expect(shownTags()).toEqual(["Sea", "seaside"]);
    await typeMatch("x");
    expect(shownTags()).toEqual([]);
    expect(popover()?.textContent).toContain("No tags match.");
    await act(async () => clear()?.click());
    expect(onChange).toHaveBeenLastCalledWith({ tags: [] });
});

it("offers Clear only while the condition is in effect", async () => {
    await renderBar({ tags: [] });
    await open("Tags");
    expect(clear()).toBeUndefined();
    await open("Kinds");
    expect(clear()).toBeUndefined();
    await renderBar({ tags: [], kinds: ["image"] });
    await act(async () => clear()?.click());
    expect(onChange).toHaveBeenLastCalledWith({ tags: [] });
});

it("names a Scope that differs from the default, and a timeline Shelf has no Scope button", async () => {
    await renderBar({ tags: [], flat: true, archives: true });
    expect(button("Scope").textContent).toBe("Scope Do not include subfolders");
    await renderBar({ tags: [], archives: true });
    expect(button("Scope").textContent).toBe("Scope Also look inside archives");
    await renderBar({ tags: [], archives: true }, "normalShelf");
    await open("Scope");
    expect(popover()?.querySelector("#search-flat")).toBeNull();
    expect(popover()?.querySelector("#search-archives")).not.toBeNull();
    await renderBar({ tags: [] }, "timelineShelf");
    expect(buttons().map((candidate) => candidate.textContent?.split(" ")[0])).toEqual(["Kinds", "Rating", "Tags"]);
});

it("follows what a Shelf's Filter leaves to the bar", async () => {
    await renderBar({ tags: [], kinds: ["image", "folder"] }, "normalShelf", {
        rating: false,
        kinds: ["image", "video"],
    });
    expect(buttons().map((candidate) => candidate.textContent)).toEqual([
        // A kind that the Shelf does not offer is not shown, as the listing ignores it.
        "Kinds Image",
        "Tags Any",
        "Scope Default",
    ]);
    await open("Kinds");
    expect([...(popover()?.querySelectorAll("label") ?? [])].map((label) => label.textContent)).toEqual([
        "Image",
        "Video",
    ]);
});

it("puts the kinds, the rating, the tags, and then the Scope in the sheet of a narrow screen", async () => {
    await renderBar({ tags: ["trip"] }, "folder", undefined, true);
    const opener = host.querySelector<HTMLButtonElement>('button[aria-label="Conditions (1)"]');
    await act(async () => opener?.click());
    const sheet = document.querySelector<HTMLElement>("[role=dialog]");
    const fields = [
        ...(sheet?.querySelectorAll<HTMLElement>("fieldset, [role=radiogroup], button[aria-haspopup], label") ?? []),
    ];
    const names = fields
        .map((field) => field.getAttribute("aria-label") ?? field.textContent)
        .filter((name) => ["Kinds", "Rating", "Tags: trip", "Do not include subfolders"].includes(name ?? ""));
    expect(names).toEqual(["Kinds", "Rating", "Tags: trip", "Do not include subfolders"]);
});
