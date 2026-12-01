// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { librariesQuery } from "../library/queries";
import type { TreeExcluded, TreeLibrary } from "../library/tree";
import type { BrowseLocation, ShelfStart } from "../location";
import { ShelfTree } from "./ShelfTree";

const tree = vi.hoisted(() => ({
    props: undefined as
        | undefined
        | {
              roots: TreeLibrary[];
              excluded: TreeExcluded;
              location: BrowseLocation | undefined;
              onSelect: (location: BrowseLocation) => void;
              ignore?: (place: ShelfStart) => void;
          },
}));
vi.mock("./Tree", () => ({
    Tree: (props: NonNullable<typeof tree.props>) => {
        tree.props = props;
        return <div data-tree />;
    },
}));

const host = document.createElement("div");
const root = createRoot(host);
let client: QueryClient;

beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    document.body.append(host);
    client = new QueryClient();
    client.setQueryData(librariesQuery.queryKey, [
        { id: "photos", name: "Photos", readonly: false },
        { id: "videos", name: "Videos", readonly: false },
    ]);
});
afterEach(async () => {
    await act(async () => root.render(null));
    client.clear();
    host.remove();
    tree.props = undefined;
});

const place = (libraryId: string, path: string): ShelfStart => ({ libraryId, path });
async function render(props: Partial<Parameters<typeof ShelfTree>[0]>) {
    await act(async () =>
        root.render(
            <QueryClientProvider client={client}>
                <ShelfTree starts={[]} excludes={[]} node={undefined} onSelect={vi.fn()} {...props} />
            </QueryClientProvider>,
        ),
    );
}

it("roots the tree at the starts, each shown by its Library name and Library-relative path", async () => {
    await render({ starts: [place("photos", "/trips"), place("videos", "/"), place("photos", "/a/b")] });
    expect(tree.props?.roots).toEqual([
        { id: "photos", name: "Photos/trips", path: "/trips" },
        { id: "videos", name: "Videos", path: "/" },
        { id: "photos", name: "Photos/a/b", path: "/a/b" },
    ]);
});

it("shows a start under another start of the same Library only under that one, and a start at or under an excluded place not at all", async () => {
    await render({
        starts: [
            place("photos", "/a/b"),
            place("photos", "/a"),
            place("videos", "/a"),
            place("photos", "/x"),
            place("photos", "/x"),
            place("photos", "/old/y"),
            place("photos", "/cache"),
        ],
        excludes: [place("photos", "/old"), place("photos", "/cache")],
    });
    expect(tree.props?.roots.map((tree) => `${tree.id}${tree.path}`)).toEqual(["photos/a", "videos/a", "photos/x"]);
});

it("leaves out the excluded places and what is under them, and not a sibling that only starts with the name", async () => {
    await render({ starts: [place("photos", "/")], excludes: [place("photos", "/a/cache"), place("videos", "/")] });
    const excluded = tree.props?.excluded;
    expect(excluded?.("photos", "/a/cache")).toBe(true);
    expect(excluded?.("photos", "/a/cache/deep")).toBe(true);
    expect(excluded?.("photos", "/a/cachet")).toBe(false);
    expect(excluded?.("photos", "/a")).toBe(false);
    expect(excluded?.("videos", "/anything")).toBe(true);
});

it("highlights the open node and reports a pressed node as a Library and a path", async () => {
    const onSelect = vi.fn();
    await render({ starts: [place("photos", "/")], node: place("photos", "/a"), onSelect });
    expect(tree.props?.location).toEqual({ libraryId: "photos", path: "/a" });
    await act(async () => tree.props?.onSelect({ libraryId: "photos", path: "/a/b" }));
    expect(onSelect).toHaveBeenCalledWith({ libraryId: "photos", path: "/a/b" });
});

it("offers the context menu of a node only when the Shelf can take an excluded place", async () => {
    await render({ starts: [place("photos", "/")] });
    expect(tree.props?.ignore).toBeUndefined();
    const ignore = vi.fn();
    await render({ starts: [place("photos", "/")], ignore });
    expect(tree.props?.ignore).toBe(ignore);
});

it("does not show a start whose Library does not exist as a root of its own", async () => {
    client.setQueryData(librariesQuery.queryKey, [{ id: "photos", name: "Photos", readonly: false }]);
    await render({ starts: [place("gone", "/"), place("photos", "/")] });
    // The Tree drops the roots of missing Libraries itself, so this keeps the name it would show.
    expect(tree.props?.roots.map((tree) => tree.id)).toEqual(["gone", "photos"]);
    expect(tree.props?.roots[0]?.name).toBe("gone");
});
