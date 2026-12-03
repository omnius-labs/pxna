import { useRouterState } from "@tanstack/react-router";
import { useCallback, useEffect, useState } from "react";

import { browseHref, type SearchConditions } from "../location";
import { isTypingTarget } from "./shortcuts";

/// The requests that "このフォルダ内を検索" made, by the token that the move to the folder carries in its history state, to the place that is to open its bar.
/// The token travels with the move itself, so a move that is cancelled (the dialog that asks whether to discard a Shelf's unsaved changes, answered with cancel)
/// or that ends elsewhere leaves a token that no location carries, and a later visit to the folder has none.
const requests = new Map<string, string>();
let lastToken = 0;
/// The places whose screen is shown now, with what shows their bar.
const shownPlaces = new Map<string, () => void>();

declare module "@tanstack/history" {
    interface HistoryState {
        /// The token of a request to open the search bar of the place that the location shows.
        searchBar?: string;
    }
}

/// Moves to the folder in folder view and asks for its search bar to be open, with its field focused, once that move shows the folder.
/// When the folder is already shown, the move replaces its location instead of adding to the history.
export function searchInFolder(
    navigate: (options: { href: string; state?: { searchBar: string }; replace?: boolean }) => unknown,
    libraryId: string,
    path: string,
): void {
    const place = folderPlace(libraryId, path);
    // `crypto.randomUUID` is only in secure contexts, and the web client can be served over plain http.
    const token = `${Date.now()}-${++lastToken}`;
    // Only the latest request is kept, so the tokens of moves that never happened do not pile up.
    requests.clear();
    requests.set(token, place);
    void navigate({
        href: browseHref({ libraryId, path }),
        state: { searchBar: token },
        ...(shownPlaces.has(place) ? { replace: true } : {}),
    });
}

/// The place name of a folder, which `useSearchBar` is given in folder view.
export function folderPlace(libraryId: string, path: string): string {
    return `folder:${libraryId}:${path}`;
}

/// The place name of a Shelf and its node.
export function shelfPlace(id: string, node: string | undefined): string {
    return `shelf:${id}:${node ?? ""}`;
}

interface SearchBarOptions {
    /// The folder, or the Shelf and its node, that is listed. Moving to another place closes the bar.
    place: string;
    /// The search in the URL of the place, which opens the bar when there is one.
    search: SearchConditions | undefined;
    /// The search bar belongs to the wide screen's `/`; the narrow screen opens it with the header's button.
    narrow: boolean;
    /// Replaces the URL of the place with this search, or without one, which does not push onto history.
    write: (next: SearchConditions | undefined) => void;
}

/// The state of the search bar of a place: whether it is shown, and when its field is to be focused.
/// It is shown while the URL has a search or the owner opened it, and moving to another place closes it. A place's URL is the only home of its search.
export function useSearchBar({ place, search, narrow, write }: SearchBarOptions) {
    const [open, setOpen] = useState(false);
    const [focusRequest, setFocusRequest] = useState(0);
    // Correct it while drawing, because correcting it in an effect redraws twice.
    const [seenPlace, setSeenPlace] = useState(place);
    if (place !== seenPlace) {
        setSeenPlace(place);
        setOpen(false);
    }
    const show = useCallback(() => {
        setOpen(true);
        setFocusRequest((count) => count + 1);
    }, []);

    useEffect(() => {
        shownPlaces.set(place, show);
        return () => {
            if (shownPlaces.get(place) === show) shownPlaces.delete(place);
        };
    }, [place, show]);

    // The request opens the bar once, for the location that the move made.
    const token = useRouterState({ select: (state) => state.location.state.searchBar });
    useEffect(() => {
        if (token === undefined || requests.get(token) !== place) return;
        requests.delete(token);
        show();
    }, [token, place, show]);

    useEffect(() => {
        if (narrow) return;
        const keyDown = (event: KeyboardEvent) => {
            if (
                event.key !== "/" ||
                event.altKey ||
                event.ctrlKey ||
                event.metaKey ||
                isTypingTarget(event.target) ||
                document.querySelector('[role="dialog"], [role="alertdialog"]')
            )
                return;
            event.preventDefault();
            show();
        };
        window.addEventListener("keydown", keyDown);
        return () => window.removeEventListener("keydown", keyDown);
    }, [narrow, show]);

    return {
        visible: open || search !== undefined,
        focusRequest,
        show,
        /// Closes the bar and clears the search.
        close: () => {
            setOpen(false);
            if (search !== undefined) write(undefined);
        },
        /// Applies a change of the search. The bar stays open even when the change leaves no query in the URL.
        change: (next: SearchConditions) => {
            setOpen(true);
            write(next);
        },
    };
}
