import { pathSegments } from "../location";

/// A matcher for a Shelf's exclusion patterns against the Library-relative paths of several Libraries.
/// A pattern whose first segment is a Library name applies only to that Library; a pattern starting with `**/` applies to every Library.
export interface ExcludePatterns {
    isExcluded(libraryId: string, path: string): boolean;
}

interface LibraryName {
    id: string;
    name: string;
}

/// Compiles `patterns` once. A pattern ending in `/**` also excludes the folder before it, so its prefix is matched too.
export function compileExcludePatterns(
    patterns: readonly string[],
    libraries: readonly LibraryName[],
): ExcludePatterns {
    const names = new Map(libraries.map((library) => [library.id, library.name]));
    const known = new Set(names.values());
    const byLibrary = new Map<string, RegExp[]>();
    const global: RegExp[] = [];
    const compiled = (pattern: string): RegExp[] => {
        const patterns = expandBraces(pattern.trim()).flatMap((expanded) => {
            const expressions = [globToRegExp(expanded)];
            if (expanded.endsWith("/**")) {
                const prefix = expanded.slice(0, -3);
                if (prefix !== "") expressions.push(globToRegExp(prefix));
            }
            return expressions;
        });
        return patterns;
    };
    for (const pattern of patterns) {
        const trimmed = pattern.trim();
        if (trimmed === "") continue;
        const slash = trimmed.indexOf("/");
        const first = slash < 0 ? trimmed : trimmed.slice(0, slash);
        const rest = slash < 0 ? "" : trimmed.slice(slash + 1);
        if (known.has(first)) {
            const expression = compiled(rest === "" ? "**" : rest);
            for (const library of libraries) {
                if (library.name === first) {
                    byLibrary.set(library.id, [...(byLibrary.get(library.id) ?? []), ...expression]);
                }
            }
        } else {
            global.push(...compiled(trimmed));
        }
    }
    return {
        isExcluded(libraryId: string, path: string): boolean {
            const expressions = [...global, ...(byLibrary.get(libraryId) ?? [])];
            if (expressions.length === 0) return false;
            const segments = pathSegments(path);
            for (let end = 0; end <= segments.length; end += 1) {
                const prefix = segments.slice(0, end).join("/");
                if (expressions.some((expression) => expression.test(prefix))) return true;
            }
            return false;
        },
    };
}

/// Expands `{a,b}` alternatives. A brace without a comma still selects its content.
function expandBraces(pattern: string): string[] {
    const start = pattern.indexOf("{");
    if (start < 0) return [pattern];
    let depth = 0;
    let end = -1;
    for (let index = start; index < pattern.length; index += 1) {
        if (pattern[index] === "{") depth += 1;
        else if (pattern[index] === "}") {
            depth -= 1;
            if (depth === 0) {
                end = index;
                break;
            }
        }
    }
    if (end < 0) return [pattern];
    const head = pattern.slice(0, start);
    const body = pattern.slice(start + 1, end);
    const tail = pattern.slice(end + 1);
    const parts: string[] = [];
    let bodyDepth = 0;
    let last = 0;
    for (let index = 0; index < body.length; index += 1) {
        if (body[index] === "{") bodyDepth += 1;
        else if (body[index] === "}") bodyDepth -= 1;
        else if (body[index] === "," && bodyDepth === 0) {
            parts.push(body.slice(last, index));
            last = index + 1;
        }
    }
    parts.push(body.slice(last));
    return parts.flatMap((part) => expandBraces(`${head}${part}${tail}`));
}

/// Converts the supported glob forms to a regular expression: `*` within a segment, `**` across segments, `?`, and `[...]`.
function globToRegExp(pattern: string): RegExp {
    let expression = "^";
    let index = 0;
    while (index < pattern.length) {
        const character = pattern[index] ?? "";
        if (character === "*" && pattern[index + 1] === "*") {
            if (pattern[index + 2] === "/") {
                expression += "(?:.*/)?";
                index += 3;
            } else {
                expression += ".*";
                index += 2;
            }
        } else if (character === "*") {
            expression += "[^/]*";
            index += 1;
        } else if (character === "?") {
            expression += "[^/]";
            index += 1;
        } else if (character === "[") {
            const close = pattern.indexOf("]", index + 1);
            if (close < 0) {
                expression += "\\[";
                index += 1;
            } else {
                let content = pattern.slice(index + 1, close);
                if (content.startsWith("!")) content = `^${content.slice(1)}`;
                expression += `[${content}]`;
                index = close + 1;
            }
        } else {
            expression += /[\\^$.*+?()[\]{}|]/.test(character) ? `\\${character}` : character;
            index += 1;
        }
    }
    return new RegExp(`${expression}$`, "i");
}
