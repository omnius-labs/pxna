// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { entryQuery, librariesQuery } from "../library/queries";
import type { TreeExcluded, TreeLibrary } from "../library/tree";
import type { BrowseLocation, ShelfLocation } from "../location";
import { ShelfTree } from "./ShelfTree";

const tree = vi.hoisted(() => ({
    props: undefined as
        | undefined
        | {
              roots: TreeLibrary[];
              excluded: TreeExcluded;
              location: BrowseLocation | undefined;
              onSelect: (location: BrowseLocation) => void;
              ignore?: (place: ShelfLocation) => void;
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

const place = (libraryId: string, path: string): ShelfLocation => ({ libraryId, path });
async function render(props: Partial<Parameters<typeof ShelfTree>[0]>) {
    await act(async () =>
        root.render(
            <QueryClientProvider client={client}>
                <ShelfTree locations={[]} excludes={[]} node={undefined} onSelect={vi.fn()} {...props} />
            </QueryClientProvider>,
        ),
    );
}

it("roots the tree at the locations, each shown by its Library name and Library-relative path", async () => {
    await render({ locations: [place("photos", "/trips"), place("videos", "/"), place("photos", "/a/b")] });
    // A location below a Library's root is not known to be writable until it has been read, which the tree takes as read-only.
    expect(tree.props?.roots).toEqual([
        { id: "photos", name: "Photos/trips", path: "/trips", readonly: false },
        { id: "videos", name: "Videos", path: "/", readonly: false },
        { id: "photos", name: "Photos/a/b", path: "/a/b", readonly: false },
    ]);
});

it("gives a location the read-only state of its Library apart from its own, and its kind", async () => {
    client.setQueryData(librariesQuery.queryKey, [
        { id: "photos", name: "Photos", readonly: false },
        { id: "vault", name: "Vault", readonly: true },
        { id: "vault2", name: "Vault2", readonly: true },
    ]);
    const face = (path: string, kind: "folder" | "file", readonly: boolean) =>
        client.setQueryData(entryQuery("photos", path).queryKey, {
            path,
            name: path.slice(1),
            kind,
            metadata: { size: 0, readonly },
            ...(kind === "file" ? { file: { archive: true } } : {}),
        } as never);
    face("/locked", "folder", true);
    face("/work", "folder", false);
    face("/pack.zip", "file", false);
    client.setQueryData(entryQuery("vault", "/dir").queryKey, {
        path: "/dir",
        name: "dir",
        kind: "folder",
        metadata: { size: 0, readonly: false },
    } as never);
    await render({
        locations: [
            place("photos", "/locked"),
            place("photos", "/work"),
            place("photos", "/pack.zip"),
            place("vault", "/dir"),
            place("vault2", "/"),
        ],
    });
    expect(
        tree.props?.roots.map(({ name, readonly, ownReadonly, kind }) => ({ name, readonly, ownReadonly, kind })),
    ).toEqual([
        { name: "Photos/locked", readonly: false, ownReadonly: true, kind: "folder" },
        { name: "Photos/work", readonly: false, ownReadonly: false, kind: "folder" },
        { name: "Photos/pack.zip", readonly: false, ownReadonly: false, kind: "archive" },
        { name: "Vault/dir", readonly: true, ownReadonly: false, kind: "folder" },
        { name: "Vault2", readonly: true, ownReadonly: undefined, kind: undefined },
    ]);
});

it("shows a location under another location of the same Library only under that one, and a location at or under an excluded place not at all", async () => {
    await render({
        locations: [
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
    await render({ locations: [place("photos", "/")], excludes: [place("photos", "/a/cache"), place("videos", "/")] });
    const excluded = tree.props?.excluded;
    expect(excluded?.("photos", "/a/cache")).toBe(true);
    expect(excluded?.("photos", "/a/cache/deep")).toBe(true);
    expect(excluded?.("photos", "/a/cachet")).toBe(false);
    expect(excluded?.("photos", "/a")).toBe(false);
    expect(excluded?.("videos", "/anything")).toBe(true);
});

it("highlights the open node and reports a pressed node as a Library and a path", async () => {
    const onSelect = vi.fn();
    await render({ locations: [place("photos", "/")], node: place("photos", "/a"), onSelect });
    expect(tree.props?.location).toEqual({ libraryId: "photos", path: "/a" });
    await act(async () => tree.props?.onSelect({ libraryId: "photos", path: "/a/b" }));
    expect(onSelect).toHaveBeenCalledWith({ libraryId: "photos", path: "/a/b" });
});

it("offers the context menu of a node only when the Shelf can take an excluded place", async () => {
    await render({ locations: [place("photos", "/")] });
    expect(tree.props?.ignore).toBeUndefined();
    const ignore = vi.fn();
    await render({ locations: [place("photos", "/")], ignore });
    expect(tree.props?.ignore).toBe(ignore);
});

it("does not show a location whose Library does not exist as a root of its own", async () => {
    client.setQueryData(librariesQuery.queryKey, [{ id: "photos", name: "Photos", readonly: false }]);
    await render({ locations: [place("gone", "/"), place("photos", "/")] });
    // The Tree drops the roots of missing Libraries itself, so this keeps the name it would show.
    expect(tree.props?.roots.map((tree) => tree.id)).toEqual(["gone", "photos"]);
    expect(tree.props?.roots[0]?.name).toBe("gone");
});
