import { queryOptions } from "@tanstack/react-query";

import { api, unwrap } from "../api/client";
import type { components } from "../api/schema";
import { entryAddress } from "../location";

export type MediaInfo = components["schemas"]["MediaInfo"];

export const librariesQuery = queryOptions({
    queryKey: ["libraries"],
    queryFn: async () => unwrap(await api.GET("/libraries")).libraries,
});

export function folderQuery(libraryId: string, path: string) {
    return queryOptions({
        queryKey: ["folder", libraryId, path],
        queryFn: async ({ signal }) =>
            unwrap(
                await api.GET("/libraries/{libraryId}/entries/metadata", {
                    params: { path: { libraryId }, query: { path, view: "folder" } },
                    signal,
                }),
            ).entry,
    });
}

/// An Entry as its Library lists it: a folder as a folder, and a file, an archive included, as a file. A location of a Shelf is read this way, since renaming or deleting an archive acts on its file.
export function entryQuery(libraryId: string, path: string) {
    return queryOptions({
        queryKey: ["entry-face", libraryId, path],
        queryFn: async ({ signal }) =>
            unwrap(
                await api.GET("/libraries/{libraryId}/entries/metadata", {
                    params: { path: { libraryId }, query: { path } },
                    signal,
                }),
            ).entry,
    });
}

/// 画像か動画のメディア情報。動画の再生と情報パネルが同じキーで共有し、同時の要求と結果をまとめる。
export function mediaInfoQuery(scope: string, scopedPath: string) {
    const { libraryId, path } = entryAddress(scope, scopedPath);
    return queryOptions({
        queryKey: ["media-info", libraryId, path],
        queryFn: async ({ signal }): Promise<MediaInfo> =>
            unwrap(
                await api.GET("/libraries/{libraryId}/entries/media", {
                    params: { path: { libraryId }, query: { path } },
                    signal,
                }),
            ).mediaInfo,
        staleTime: 0,
        retry: false,
    });
}
