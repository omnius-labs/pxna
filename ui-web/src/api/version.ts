import { queryOptions } from "@tanstack/react-query";

import { api, unwrap } from "./client";

/// `GET /version`。daemon の版と、更新の確認で見つかった新しいリリース。
///
/// 起動してから最初の 1 回だけ読み、更新の有無は daemon が起動中に変えない前提で保持する。
export const versionQuery = queryOptions({
    queryKey: ["version"],
    queryFn: async () => unwrap(await api.GET("/version")),
    staleTime: Infinity,
    gcTime: Infinity,
    retry: false,
});
