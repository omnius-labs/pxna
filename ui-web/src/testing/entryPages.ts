/// Answers of `POST /entries` in the shapes of the contract, for the tests that mock the API client.

import type { components } from "../api/schema";

type Warnings = components["schemas"]["EntryWarnings"];

export const NO_WARNINGS: Warnings = { cutOffLocations: [], walkedLocations: [], missingLocations: [] };

/// A successful answer of the API client.
export function answered<T>(data: T) {
    return { data, response: new Response(null, { status: 200 }) };
}

interface OffsetPage {
    offset?: number;
    totalCount?: number;
    snapshot?: string;
    warnings?: Partial<Warnings>;
}

function offsetPage(count: number, { offset = 0, totalCount = count, snapshot = "s" }: OffsetPage) {
    return { kind: "offset" as const, offset, totalCount, snapshot };
}

/// An offset page of the Entries of one Library.
export function entryPage<T>(libraryId: string, entries: readonly T[], options: OffsetPage = {}) {
    return answered({
        items: entries.map((entry) => ({ libraryId, entry })),
        page: offsetPage(entries.length, options),
        warnings: { ...NO_WARNINGS, ...options.warnings },
    });
}

/// An offset page of the summaries of the direct children of one folder.
export function summaryPage<T>(libraryId: string, summaries: readonly T[], options: OffsetPage = {}) {
    return answered({
        summaries: summaries.map((summary) => ({ libraryId, summary })),
        page: offsetPage(summaries.length, options),
        warnings: { ...NO_WARNINGS, ...options.warnings },
    });
}

/// A page in timeline-date order, whose items name their Library themselves.
export function cursorPage<T>(items: readonly T[], cursors: { previous?: string; next?: string } = {}) {
    return answered({ items, page: { kind: "cursor" as const, ...cursors }, warnings: NO_WARNINGS });
}

/// The answer of `GET /capabilities` of a daemon that offers no summary listing, so folders are read in full.
export const FULL_LISTING_CAPABILITIES = answered({
    summaryListing: false,
    entryDetails: false,
    childProbes: false,
    performanceLogging: false,
});
