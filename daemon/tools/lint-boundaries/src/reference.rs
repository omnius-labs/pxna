use proc_macro2::{TokenStream, TokenTree};
use syn::{
    ItemExternCrate, ItemMod, ItemUse, Macro, Path, UseTree,
    spanned::Spanned as _,
    visit::{self, Visit},
};

/// A path that a source file names, with `self` and `super` resolved against the file's module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    pub segments: Vec<String>,
    pub line: usize,
}

impl Reference {
    pub fn starts_with(&self, prefix: &[&str]) -> bool {
        self.segments.len() >= prefix.len() && self.segments.iter().zip(prefix).all(|(left, right)| left == right)
    }
}

/// Collects every path of a file: `use` trees (flattened), qualified paths in code, types and patterns,
/// the token paths inside macros, and `extern crate`, including those inside test modules.
pub struct ReferenceCollector {
    module: Vec<String>,
    references: Vec<Reference>,
}

impl ReferenceCollector {
    pub fn collect(file: &syn::File, module: Vec<String>) -> Vec<Reference> {
        let mut collector = Self { module, references: Vec::new() };
        collector.visit_file(file);
        collector.references
    }

    fn resolve(&self, segments: Vec<String>) -> Vec<String> {
        let mut resolved = Vec::new();
        let mut rest = segments.as_slice();
        match rest.first().map(String::as_str) {
            Some("crate") => {}
            Some("self") => {
                resolved.push("crate".to_string());
                resolved.extend(self.module.iter().cloned());
                rest = &rest[1..];
            }
            Some("super") => {
                let mut module = self.module.clone();
                while rest.first().map(String::as_str) == Some("super") {
                    module.pop();
                    rest = &rest[1..];
                }
                resolved.push("crate".to_string());
                resolved.extend(module);
            }
            _ => {}
        }
        resolved.extend(rest.iter().cloned());
        resolved
    }

    fn add(&mut self, segments: Vec<String>, line: usize) {
        if segments.is_empty() {
            return;
        }
        let segments = self.resolve(segments);
        self.references.push(Reference { segments, line });
    }

    fn flatten(&mut self, prefix: &[String], tree: &UseTree) {
        match tree {
            UseTree::Path(path) => {
                let mut next = prefix.to_vec();
                next.push(path.ident.to_string());
                self.flatten(&next, &path.tree);
            }
            UseTree::Name(name) => {
                let mut next = prefix.to_vec();
                if name.ident != "self" {
                    next.push(name.ident.to_string());
                }
                self.add(next, name.ident.span().start().line);
            }
            UseTree::Rename(rename) => {
                let mut next = prefix.to_vec();
                if rename.ident != "self" {
                    next.push(rename.ident.to_string());
                }
                self.add(next, rename.ident.span().start().line);
            }
            UseTree::Glob(glob) => self.add(prefix.to_vec(), glob.star_token.span().start().line),
            UseTree::Group(group) => group.items.iter().for_each(|item| self.flatten(prefix, item)),
        }
    }

    /// Reads `a::b::c` runs out of the tokens of a macro call, which the syntax tree does not parse.
    fn scan_tokens(&mut self, tokens: TokenStream) {
        let tokens = tokens.into_iter().collect::<Vec<_>>();
        let mut index = 0;
        while index < tokens.len() {
            match &tokens[index] {
                TokenTree::Group(group) => {
                    self.scan_tokens(group.stream());
                    index += 1;
                }
                TokenTree::Ident(first) => {
                    let line = first.span().start().line;
                    let mut segments = vec![first.to_string()];
                    index += 1;
                    while let (Some(TokenTree::Punct(a)), Some(TokenTree::Punct(b)), Some(TokenTree::Ident(next))) =
                        (tokens.get(index), tokens.get(index + 1), tokens.get(index + 2))
                        && a.as_char() == ':'
                        && b.as_char() == ':'
                    {
                        segments.push(next.to_string());
                        index += 3;
                    }
                    if segments.len() > 1 || segments[0] == "omnius_pxna_interface" {
                        self.add(segments, line);
                    }
                }
                _ => index += 1,
            }
        }
    }
}

impl<'ast> Visit<'ast> for ReferenceCollector {
    fn visit_item_use(&mut self, item: &'ast ItemUse) {
        self.flatten(&[], &item.tree);
    }

    fn visit_item_extern_crate(&mut self, item: &'ast ItemExternCrate) {
        self.add(vec![item.ident.to_string()], item.ident.span().start().line);
    }

    fn visit_item_mod(&mut self, item: &'ast ItemMod) {
        self.module.push(item.ident.to_string());
        visit::visit_item_mod(self, item);
        self.module.pop();
    }

    fn visit_path(&mut self, path: &'ast Path) {
        let segments = path.segments.iter().map(|segment| segment.ident.to_string()).collect::<Vec<_>>();
        self.add(segments, path.span().start().line);
        visit::visit_path(self, path);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        self.scan_tokens(mac.tokens.clone());
        visit::visit_macro(self, mac);
    }
}
