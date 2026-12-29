//! Templates: the files a workspace starts from, and the rules `wb upgrade` follows.
//!
//! A template is a directory:
//!
//! ```text
//! template.toml               description, layers, document types, inheritance, upgrade rules
//! files/                      rendered into every workspace
//! layers/<layer>/             rendered when the layer is enabled
//! worktree/files/             rendered into every new worktree
//! worktree/layers/<layer>/    rendered into every new worktree when the layer is enabled
//! ```
//!
//! Worktree files see the workspace's variables plus `workspace_root`, `repo`, `branch`,
//! and `worktree` (its path in the workspace).
//!
//! File names: a path component starting with `dot_` becomes `.` (`dot_claude` is
//! `.claude`), and a `.jinja` suffix marks a `MiniJinja` template; the suffix is dropped.
//! Other files are copied byte for byte. A `.jinja` file that renders to nothing is left
//! out.
//!
//! Templates come from your config directory (`~/.config/workbay/templates/<name>/`) or
//! are built into the binary; yours win on a name clash. A template can inherit from
//! another with `extends`, replacing files by path and adding layers and rules.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use include_dir::{Dir, include_dir};
use minijinja::syntax::SyntaxConfig;
use minijinja::{Environment, UndefinedBehavior};
use serde::{Deserialize, Serialize};

use crate::doc_types::{self, TypeSpec, Types};
use crate::{config, manifest, state};

static BUILTIN: Dir<'static> = include_dir!("$CARGO_MANIFEST_DIR/templates");

const SPEC_FILE: &str = "template.toml";
const FILES_DIR: &str = "files/";
const LAYERS_DIR: &str = "layers/";
const WORKTREE_FILES_DIR: &str = "worktree/files/";
const WORKTREE_LAYERS_DIR: &str = "worktree/layers/";
const JINJA_SUFFIX: &str = ".jinja";
const DOT_PREFIX: &str = "dot_";
const MAX_INHERITANCE: usize = 8;

/// Template files keyed by their path inside the template, before `dot_` and `.jinja`
/// handling.
type SourceFiles = BTreeMap<String, Vec<u8>>;

/// Where a template was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Builtin,
    User(PathBuf),
}

impl Source {
    pub fn describe(&self) -> String {
        match self {
            Source::Builtin => "built-in".to_owned(),
            Source::User(path) => path.display().to_string(),
        }
    }
}

/// `template.toml`.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Spec {
    description: String,
    extends: Option<String>,
    default_layers: Option<Vec<String>>,
    layers: BTreeMap<String, LayerSpec>,
    types: BTreeMap<String, TypeSpec>,
    exclude: Vec<String>,
    upgrade: UpgradeRules,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct LayerSpec {
    description: String,
}

/// How `wb upgrade` treats files, as glob patterns on output paths.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct UpgradeRules {
    /// Owned by the template: overwritten on upgrade.
    pub managed: Vec<String>,
    /// JSON files merged three ways.
    pub merge: Vec<String>,
    /// Created once, never touched again.
    pub init_only: Vec<String>,
}

impl UpgradeRules {
    fn extend(&mut self, other: UpgradeRules) {
        self.managed.extend(other.managed);
        self.merge.extend(other.merge);
        self.init_only.extend(other.init_only);
    }
}

/// An optional set of files on top of a template's base files.
#[derive(Clone, Debug, Default)]
pub struct Layer {
    pub description: String,
    files: SourceFiles,
    worktree_files: SourceFiles,
}

/// A loaded template, with everything it inherits merged in.
#[derive(Clone, Debug)]
pub struct Template {
    pub name: String,
    pub source: Source,
    pub description: String,
    /// The templates this one inherits from, nearest first.
    pub ancestors: Vec<String>,
    pub default_layers: Vec<String>,
    pub layers: BTreeMap<String, Layer>,
    pub rules: UpgradeRules,
    /// Document types, the plan type included (see `doc_types`).
    pub types: Types,
    type_specs: BTreeMap<String, TypeSpec>,
    exclude: Vec<String>,
    files: SourceFiles,
    worktree_files: SourceFiles,
    /// Which template in the chain supplies each output file, keyed by `origin_key`.
    origins: BTreeMap<String, Origin>,
}

/// Where a template's file comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    /// The template whose file it is.
    pub from: String,
    /// Whether it's the loaded template's own file, not an ancestor's. Not from the
    /// names: a template of yours can extend the built-in one of the same name.
    pub own: bool,
    /// The ancestor whose file of the same name this one replaces, if any.
    pub overrides: Option<String>,
}

/// `scope` is `""` for the workspace files, or `worktree`, with `/<layer>` for a layer's.
fn origin_key(scope: &str, path: &str) -> String {
    format!("{scope}\t{path}")
}

/// A rendered template: output path to file contents.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rendered {
    pub files: BTreeMap<String, Vec<u8>>,
}

#[derive(Clone, Debug)]
pub struct Info {
    pub name: String,
    pub source: Source,
    pub description: String,
}

pub type LayerPaths = BTreeMap<String, Vec<String>>;

/// How `wb upgrade` treats one file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileClass {
    Managed,
    Merge,
    InitOnly,
    /// Anything not matched by a rule: the workspace's own file.
    Owned,
}

/// Matches output paths against a template's upgrade rules.
#[derive(Clone, Debug)]
pub struct Classifier {
    managed: GlobSet,
    merge: GlobSet,
    init_only: GlobSet,
    /// Document type scaffolds: managed unless a rule says otherwise.
    scaffolds: Vec<String>,
}

impl Classifier {
    pub fn new(rules: &UpgradeRules) -> Result<Self> {
        Ok(Self {
            managed: glob_set(&rules.managed)?,
            merge: glob_set(&rules.merge)?,
            init_only: glob_set(&rules.init_only)?,
            scaffolds: Vec::new(),
        })
    }

    /// The scaffolds of the types the template declares, which are managed by default.
    pub fn scaffolds(&self) -> &[String] {
        &self.scaffolds
    }

    pub fn classify(&self, path: &str) -> FileClass {
        if self.managed.is_match(path) {
            FileClass::Managed
        } else if self.merge.is_match(path) {
            FileClass::Merge
        } else if self.init_only.is_match(path) {
            FileClass::InitOnly
        } else if self.scaffolds.iter().any(|scaffold| scaffold == path) {
            FileClass::Managed
        } else {
            FileClass::Owned
        }
    }
}

impl Template {
    /// Loads the template called `name`, yours first, then the built-in ones.
    pub fn load(name: &str) -> Result<Self> {
        let mut template = load_inherited(name, Lookup::UserFirst, 0)?;
        let exclude = glob_set(&template.exclude)?;
        let (excluded, files): (Vec<String>, Vec<String>) = paths_of(&template.files)?
            .into_iter()
            .partition(|path| exclude.is_match(path));
        template.types = doc_types::resolve(&template.type_specs, &files, &excluded)
            .with_context(|| format!("template '{name}': invalid [types]"))?;
        Ok(template)
    }

    /// The layers to render: the template's defaults (or `configured`, when set), plus
    /// `with`, minus `without`. Fails on a layer the template doesn't have.
    pub fn choose_layers(
        &self,
        configured: Option<&[String]>,
        with: &[String],
        without: &[String],
    ) -> Result<Vec<String>> {
        let mut layers: Vec<String> =
            configured.map_or_else(|| self.default_layers.clone(), <[String]>::to_vec);
        for layer in with {
            if !layers.contains(layer) {
                layers.push(layer.clone());
            }
        }
        layers.retain(|layer| !without.contains(layer));
        for layer in layers.iter().chain(without) {
            self.require_layer(layer)?;
        }
        Ok(layers)
    }

    fn require_layer(&self, layer: &str) -> Result<()> {
        if !self.layers.contains_key(layer) {
            let known: Vec<&str> = self.layers.keys().map(String::as_str).collect();
            let known = if known.is_empty() {
                "none".to_owned()
            } else {
                known.join(", ")
            };
            bail!(
                "template '{}' has no layer '{layer}' (its layers: {known})",
                self.name
            );
        }
        Ok(())
    }

    /// Renders the base files plus `layers`, in order, with `vars` as template variables.
    pub fn render(
        &self,
        layers: &[String],
        vars: &BTreeMap<String, toml::Value>,
    ) -> Result<Rendered> {
        let mut sets: Vec<&SourceFiles> = vec![&self.files];
        sets.extend(
            layers
                .iter()
                .filter_map(|layer| self.layers.get(layer))
                .map(|l| &l.files),
        );
        self.render_sets(&sets, layers, vars)
    }

    /// Renders the files for one worktree: the base worktree files plus those of `layers`,
    /// with `vars` (which should include the worktree variables) as template variables.
    pub fn render_worktree(
        &self,
        layers: &[String],
        vars: &BTreeMap<String, toml::Value>,
    ) -> Result<Rendered> {
        let mut sets: Vec<&SourceFiles> = vec![&self.worktree_files];
        sets.extend(
            layers
                .iter()
                .filter_map(|layer| self.layers.get(layer))
                .map(|l| &l.worktree_files),
        );
        self.render_sets(&sets, layers, vars)
    }

    fn render_sets(
        &self,
        sets: &[&SourceFiles],
        layers: &[String],
        vars: &BTreeMap<String, toml::Value>,
    ) -> Result<Rendered> {
        for layer in layers {
            self.require_layer(layer)?;
        }
        let env = environment();
        let context = render_context(vars, layers);
        let exclude = glob_set(&self.exclude)?;

        let mut files = BTreeMap::new();
        for set in sets {
            for (source_path, contents) in *set {
                let (path, is_template) = output_path(source_path)?;
                if exclude.is_match(&path) {
                    continue;
                }
                if !is_template {
                    files.insert(path, contents.clone());
                    continue;
                }
                let text = std::str::from_utf8(contents).with_context(|| {
                    format!("{source_path} in template '{}' isn't UTF-8", self.name)
                })?;
                let rendered = env
                    .render_named_str(source_path, text, context.clone())
                    .with_context(|| {
                        format!("couldn't render {source_path} in template '{}'", self.name)
                    })?;
                if !rendered.trim().is_empty() {
                    files.insert(path, rendered.into_bytes());
                }
            }
        }
        Ok(Rendered { files })
    }

    pub fn output_paths(&self) -> Result<(Vec<String>, LayerPaths)> {
        let base = paths_of(&self.files)?;
        let mut layers = BTreeMap::new();
        for (name, layer) in &self.layers {
            layers.insert(name.clone(), paths_of(&layer.files)?);
        }
        Ok((base, layers))
    }

    /// Which template in the chain supplies a file: `layer` is the layer it's in, if
    /// any, and `worktree` whether it's a worktree file.
    pub fn origin(&self, path: &str, layer: Option<&str>, worktree: bool) -> Option<&Origin> {
        let scope = match (worktree, layer) {
            (false, None) => String::new(),
            (false, Some(layer)) => format!("/{layer}"),
            (true, None) => "worktree".to_owned(),
            (true, Some(layer)) => format!("worktree/{layer}"),
        };
        self.origins.get(&origin_key(&scope, path))
    }

    /// Like `output_paths`, for the files rendered into worktrees.
    pub fn worktree_output_paths(&self) -> Result<(Vec<String>, LayerPaths)> {
        let base = paths_of(&self.worktree_files)?;
        let mut layers = BTreeMap::new();
        for (name, layer) in &self.layers {
            let paths = paths_of(&layer.worktree_files)?;
            if !paths.is_empty() {
                layers.insert(name.clone(), paths);
            }
        }
        Ok((base, layers))
    }

    pub fn classifier(&self) -> Result<Classifier> {
        let mut classifier = Classifier::new(&self.rules)?;
        // Only the types this template (or one it extends) declares: in a template without
        // [types.plan], notes/plans/TEMPLATE.md is an ordinary file the workspace owns.
        classifier.scaffolds = self
            .types
            .iter()
            .filter(|(name, _)| self.type_specs.contains_key(*name))
            .map(|(_, doc_type)| doc_type.scaffold())
            .collect();
        Ok(classifier)
    }
}

fn paths_of(files: &SourceFiles) -> Result<Vec<String>> {
    files
        .keys()
        .map(|p| output_path(p).map(|(path, _)| path))
        .collect()
}

/// Every template you could use, yours first where names clash.
pub fn list() -> Result<Vec<Info>> {
    let mut found: BTreeMap<String, Info> = BTreeMap::new();
    for dir in BUILTIN.dirs() {
        let name = dir.path().to_string_lossy().into_owned();
        if let Some(raw) = builtin_files(&name) {
            let spec = parse_spec(&name, &raw)?;
            found.insert(
                name.clone(),
                Info {
                    name,
                    source: Source::Builtin,
                    description: spec.description,
                },
            );
        }
    }
    let user_dir = config::templates_dir()?;
    if let Ok(entries) = fs::read_dir(&user_dir) {
        for entry in entries {
            let path = entry?.path();
            if !path.join(SPEC_FILE).is_file() {
                continue;
            }
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let raw = user_files(&path)?;
            let spec = parse_spec(&name, &raw)?;
            found.insert(
                name.clone(),
                Info {
                    name,
                    source: Source::User(path),
                    description: spec.description,
                },
            );
        }
    }
    Ok(found.into_values().collect())
}

/// Copies template `name`'s own files (not what it inherits) into `dest`.
pub fn eject(name: &str, dest: &Path) -> Result<()> {
    let (_, raw) = find_files(name, Lookup::UserFirst)?;
    for (path, contents) in raw {
        let target = dest.join(&path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, contents)
            .with_context(|| format!("couldn't write {}", target.display()))?;
    }
    fs::create_dir_all(dest.join(FILES_DIR))?;
    Ok(())
}

pub fn create_child(name: &str, parent: &str, dest: &Path) -> Result<()> {
    // Fail early if the parent doesn't exist.
    Template::load(parent)?;
    fs::create_dir_all(dest.join(FILES_DIR))?;
    let spec = format!(
        "# Your workbay template. It inherits everything from \"{parent}\": a file you add\n\
         # under files/ or layers/<layer>/ replaces the inherited file with the same path.\n\
         # Run `wb template show {parent}` to see the inherited files, layers, and rules.\n\
         #\n\
         # Use it with `wb init <name> --template {name}`, or make it your default with\n\
         # `template = \"{name}\"` in your config (`wb config edit`).\n\
         \n\
         description = \"My workspace template\"\n\
         extends = \"{parent}\"\n\
         \n\
         # Layers enabled when `wb init` doesn't say otherwise (default: inherited).\n\
         # default_layers = [\"claude\"]\n\
         \n\
         # Inherited files to leave out, by output path.\n\
         # exclude = [\"scripts/.gitkeep\"]\n\
         \n\
         # Describe a new layer; its files go in layers/<layer>/, and files for each new\n\
         # worktree in worktree/layers/<layer>/ (worktree/files/ for every worktree).\n\
         # [layers.mylayer]\n\
         # description = \"What this layer adds\"\n\
         \n\
         # Add a document type, or change an inherited one (only the fields you set).\n\
         # `wb new <type> \"Title\"` copies its scaffold, files/<dir>/TEMPLATE.md.\n\
         # [types.research]\n\
         # description = \"What we found out, with the date and source\"\n\
         # dir = \"notes/research\"\n\
         # file_name = \"{{date}}-{{slug}}\"   # or \"{{number}}-{{slug}}\": 0001-..., 0002-...\n\
         # required = [\"created\"]       # frontmatter fields its documents need\n\
         # strict = false                # true: gaps fail `wb doctor --strict`\n\
         \n\
         # Upgrade rules, added to the inherited ones.\n\
         # [upgrade]\n\
         # managed = []\n\
         # merge = []\n\
         # init_only = []\n"
    );
    let path = dest.join(SPEC_FILE);
    fs::write(&path, spec).with_context(|| format!("couldn't write {}", path.display()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lookup {
    UserFirst,
    BuiltinOnly,
}

fn load_inherited(name: &str, lookup: Lookup, depth: usize) -> Result<Template> {
    if depth > MAX_INHERITANCE {
        bail!("template '{name}' inherits too deeply (is there an `extends` cycle?)");
    }
    let (source, raw) = find_files(name, lookup)?;
    let parts = split_files(name, raw)?;
    let mut template = match &parts.spec.extends {
        Some(parent) => {
            // A template of yours that extends its own name means the built-in one.
            let parent_lookup = if parent == name && source != Source::Builtin {
                Lookup::BuiltinOnly
            } else {
                lookup
            };
            load_inherited(parent, parent_lookup, depth + 1)
                .with_context(|| format!("template '{name}' extends '{parent}'"))?
        }
        None => Template {
            name: String::new(),
            source: Source::Builtin,
            description: String::new(),
            ancestors: Vec::new(),
            default_layers: Vec::new(),
            layers: BTreeMap::new(),
            rules: UpgradeRules::default(),
            types: Types::new(),
            type_specs: BTreeMap::new(),
            exclude: Vec::new(),
            files: BTreeMap::new(),
            worktree_files: BTreeMap::new(),
            origins: BTreeMap::new(),
        },
    };
    if !template.name.is_empty() {
        let parent = std::mem::take(&mut template.name);
        template.ancestors.insert(0, parent);
    }
    name.clone_into(&mut template.name);
    template.source = source;
    if !parts.spec.description.is_empty() {
        template.description = parts.spec.description;
    }
    if let Some(defaults) = parts.spec.default_layers {
        template.default_layers = defaults;
    }
    for (layer, spec) in parts.spec.layers {
        let entry = template.layers.entry(layer).or_default();
        if !spec.description.is_empty() {
            entry.description = spec.description;
        }
    }
    let mut own = Own {
        origins: &mut template.origins,
        name,
        loaded: depth == 0,
    };
    for (layer, files) in parts.layer_files {
        let scope = format!("/{layer}");
        let entry = template.layers.entry(layer).or_default();
        own.replace(&mut entry.files, files, &scope);
    }
    for (layer, files) in parts.worktree_layer_files {
        let scope = format!("worktree/{layer}");
        let entry = template.layers.entry(layer).or_default();
        own.replace(&mut entry.worktree_files, files, &scope);
    }
    own.replace(
        &mut template.worktree_files,
        parts.worktree_files,
        "worktree",
    );
    own.replace(&mut template.files, parts.files, "");
    for (name, spec) in parts.spec.types {
        template.type_specs.entry(name).or_default().extend(spec);
    }
    template.rules.extend(parts.spec.upgrade);
    template.exclude.extend(parts.spec.exclude);
    for layer in &template.default_layers {
        template.require_layer(layer)?;
    }
    Ok(template)
}

/// One template's own files, as they're added to what it inherits.
struct Own<'a> {
    origins: &'a mut BTreeMap<String, Origin>,
    name: &'a str,
    /// Whether this is the template being loaded, not one it extends.
    loaded: bool,
}

impl Own<'_> {
    /// Adds the template's own files to the ones it inherits. Its file replaces an
    /// inherited one with the same output path, whichever has the `.jinja` suffix.
    fn replace(&mut self, inherited: &mut SourceFiles, own: SourceFiles, scope: &str) {
        let outputs: Vec<String> = own
            .keys()
            .filter_map(|source| output_path(source).ok().map(|(path, _)| path))
            .collect();
        for path in &outputs {
            let key = origin_key(scope, path);
            let overrides = self.origins.get(&key).map(|origin| origin.from.clone());
            self.origins.insert(
                key,
                Origin {
                    from: self.name.to_owned(),
                    own: self.loaded,
                    overrides,
                },
            );
        }
        inherited.retain(|source, _| {
            output_path(source).map_or(true, |(path, _)| !outputs.contains(&path))
        });
        inherited.extend(own);
    }
}

struct Parts {
    spec: Spec,
    files: SourceFiles,
    layer_files: BTreeMap<String, SourceFiles>,
    worktree_files: SourceFiles,
    worktree_layer_files: BTreeMap<String, SourceFiles>,
}

fn split_files(name: &str, raw: SourceFiles) -> Result<Parts> {
    let spec = parse_spec(name, &raw)?;
    let mut parts = Parts {
        spec,
        files: BTreeMap::new(),
        layer_files: BTreeMap::new(),
        worktree_files: BTreeMap::new(),
        worktree_layer_files: BTreeMap::new(),
    };
    for (path, contents) in raw {
        if let Some(rest) = path.strip_prefix(FILES_DIR) {
            parts.files.insert(rest.to_owned(), contents);
        } else if let Some(rest) = path.strip_prefix(LAYERS_DIR)
            && let Some((layer, file)) = rest.split_once('/')
        {
            parts
                .layer_files
                .entry(layer.to_owned())
                .or_default()
                .insert(file.to_owned(), contents);
        } else if let Some(rest) = path.strip_prefix(WORKTREE_FILES_DIR) {
            parts.worktree_files.insert(rest.to_owned(), contents);
        } else if let Some(rest) = path.strip_prefix(WORKTREE_LAYERS_DIR)
            && let Some((layer, file)) = rest.split_once('/')
        {
            parts
                .worktree_layer_files
                .entry(layer.to_owned())
                .or_default()
                .insert(file.to_owned(), contents);
        }
    }
    Ok(parts)
}

fn parse_spec(name: &str, raw: &SourceFiles) -> Result<Spec> {
    let Some(bytes) = raw.get(SPEC_FILE) else {
        bail!("template '{name}' has no {SPEC_FILE}");
    };
    let text = std::str::from_utf8(bytes)
        .with_context(|| format!("template '{name}': {SPEC_FILE} isn't UTF-8"))?;
    toml::from_str(text).with_context(|| format!("template '{name}': invalid {SPEC_FILE}"))
}

fn find_files(name: &str, lookup: Lookup) -> Result<(Source, SourceFiles)> {
    if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') {
        bail!("invalid template name '{name}'");
    }
    if lookup == Lookup::UserFirst {
        let dir = config::templates_dir()?.join(name);
        if dir.join(SPEC_FILE).is_file() {
            let files = user_files(&dir)?;
            return Ok((Source::User(dir), files));
        }
    }
    if let Some(files) = builtin_files(name) {
        return Ok((Source::Builtin, files));
    }
    let dir = config::templates_dir()?.join(name);
    bail!(
        "no template named '{name}': templates of yours live in {} (a team's can be cloned \
         there: `git clone <url> {}`); `wb template ls` lists the ones you have",
        dir.display(),
        dir.display()
    )
}

fn builtin_files(name: &str) -> Option<SourceFiles> {
    let dir = BUILTIN.get_dir(name)?;
    let mut files = BTreeMap::new();
    collect_builtin(dir, Path::new(name), &mut files);
    Some(files)
}

fn collect_builtin(dir: &Dir<'static>, prefix: &Path, files: &mut SourceFiles) {
    for file in dir.files() {
        let relative = file.path().strip_prefix(prefix).unwrap_or(file.path());
        files.insert(slash_path(relative), file.contents().to_vec());
    }
    for sub in dir.dirs() {
        collect_builtin(sub, prefix, files);
    }
}

fn user_files(dir: &Path) -> Result<SourceFiles> {
    let mut files = BTreeMap::new();
    collect_user(dir, dir, &mut files)?;
    Ok(files)
}

fn collect_user(base: &Path, dir: &Path, files: &mut SourceFiles) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("couldn't read {}", dir.display()))? {
        let path = entry?.path();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name == ".git" || name == ".DS_Store" {
            continue;
        }
        if path.is_dir() {
            collect_user(base, &path, files)?;
        } else {
            let relative = path
                .strip_prefix(base)
                .expect("walked paths are under the base");
            let contents =
                fs::read(&path).with_context(|| format!("couldn't read {}", path.display()))?;
            files.insert(slash_path(relative), contents);
        }
    }
    Ok(())
}

fn slash_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Maps a path inside a template to the path it renders to, and whether it's a
/// `MiniJinja` template.
fn output_path(source_path: &str) -> Result<(String, bool)> {
    let mut parts: Vec<String> = Vec::new();
    for part in source_path.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            bail!("invalid path in template: {source_path}");
        }
        match part.strip_prefix(DOT_PREFIX) {
            Some(rest) if !rest.is_empty() => parts.push(format!(".{rest}")),
            _ => parts.push(part.to_owned()),
        }
    }
    let mut is_template = false;
    if let Some(last) = parts.last_mut()
        && let Some(stripped) = last.strip_suffix(JINJA_SUFFIX)
    {
        if stripped.is_empty() {
            bail!("invalid path in template: {source_path}");
        }
        *last = stripped.to_owned();
        is_template = true;
    }
    let path = parts.join("/");
    if path == manifest::FILE_NAME
        || path.starts_with(&format!("{}/", state::DIR_NAME))
        || path == ".git"
        || path.starts_with(".git/")
    {
        bail!("templates can't write {path}: workbay manages it");
    }
    Ok((path, is_template))
}

fn environment<'source>() -> Environment<'source> {
    let mut env = Environment::new();
    env.set_undefined_behavior(UndefinedBehavior::Strict);
    // `{{ branch | shell }}`: a value quoted for a POSIX shell, for commands agents copy.
    env.add_filter("shell", |value: String| crate::shell::word(&value));
    env.set_syntax(
        SyntaxConfig::builder()
            .trim_blocks(true)
            .lstrip_blocks(true)
            .keep_trailing_newline(true)
            .build()
            .expect("the default delimiters are valid"),
    );
    env
}

fn render_context(vars: &BTreeMap<String, toml::Value>, layers: &[String]) -> minijinja::Value {
    let mut context: BTreeMap<String, minijinja::Value> = vars
        .iter()
        .map(|(key, value)| (key.clone(), to_jinja(value)))
        .collect();
    let layer_values: minijinja::Value = layers
        .iter()
        .map(|l| minijinja::Value::from(l.as_str()))
        .collect();
    context.insert("layers".to_owned(), layer_values);
    context.insert(
        "workbay_version".to_owned(),
        minijinja::Value::from(env!("CARGO_PKG_VERSION")),
    );
    minijinja::Value::from(context)
}

fn to_jinja(value: &toml::Value) -> minijinja::Value {
    match value {
        toml::Value::String(text) => minijinja::Value::from(text.as_str()),
        toml::Value::Integer(number) => minijinja::Value::from(*number),
        toml::Value::Float(number) => minijinja::Value::from(*number),
        toml::Value::Boolean(flag) => minijinja::Value::from(*flag),
        toml::Value::Datetime(datetime) => minijinja::Value::from(datetime.to_string()),
        toml::Value::Array(items) => items.iter().map(to_jinja).collect(),
        toml::Value::Table(table) => {
            let map: BTreeMap<String, minijinja::Value> = table
                .iter()
                .map(|(key, value)| (key.clone(), to_jinja(value)))
                .collect();
            minijinja::Value::from(map)
        }
    }
}

fn glob_set(patterns: &[String]) -> Result<GlobSet> {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        let glob = GlobBuilder::new(pattern)
            .literal_separator(true)
            .build()
            .with_context(|| format!("invalid glob pattern '{pattern}'"))?;
        builder.add(glob);
    }
    builder.build().context("couldn't build glob patterns")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(prefix: &str) -> BTreeMap<String, toml::Value> {
        BTreeMap::from([
            ("name".to_owned(), toml::Value::from("demo")),
            ("branch_prefix".to_owned(), toml::Value::from(prefix)),
        ])
    }

    #[test]
    fn output_paths_map_dot_prefixes_and_jinja_suffix() {
        assert_eq!(
            output_path("dot_claude/settings.json.jinja").unwrap(),
            (".claude/settings.json".to_owned(), true)
        );
        assert_eq!(
            output_path("notes/dot_gitkeep").unwrap(),
            ("notes/.gitkeep".to_owned(), false)
        );
        assert_eq!(output_path("dot_/x").unwrap(), ("dot_/x".to_owned(), false));
        assert!(output_path("../escape").is_err());
        assert!(output_path("workbay.toml").is_err());
        assert!(output_path("dot_workbay/state.toml").is_err());
        // In a worktree, `.git` is a file pointing at the repo: replacing it redirects git.
        assert!(output_path("dot_git").is_err());
        assert!(output_path("dot_git/config").is_err());
    }

    #[test]
    fn builtin_default_renders_with_and_without_claude() {
        let template = Template::load("default").unwrap();
        assert_eq!(template.default_layers, vec!["claude"]);

        let with = template
            .render(&["claude".to_owned()], &vars("me"))
            .unwrap();
        for path in [
            "AGENTS.md",
            "README.md",
            ".gitignore",
            ".ignore",
            "CLAUDE.md",
            ".claude/settings.json",
            "repos/.gitkeep",
        ] {
            assert!(with.files.contains_key(path), "missing {path}");
        }
        let settings: serde_json::Value =
            serde_json::from_slice(&with.files[".claude/settings.json"]).unwrap();
        let allow = settings["permissions"]["allow"].as_array().unwrap();
        // The workspace's settings are shared: no one person's branch prefix in them.
        assert!(
            !allow
                .iter()
                .any(|v| v.as_str().unwrap().contains("git push")),
            "{allow:?}"
        );
        for event in ["Stop", "PreCompact"] {
            let command = settings["hooks"][event][0]["hooks"][0]["command"]
                .as_str()
                .unwrap_or_else(|| panic!("no {event} hook: {settings}"));
            assert!(command.ends_with("wb plan check --hook"), "{command}");
        }
        // Clones and worktrees go through wb, so doing them with git directly needs a yes.
        assert!(allow.iter().any(|v| v == "Bash(git worktree list*)"));
        for bypass in [
            "Bash(git worktree*)",
            "Bash(git clone*)",
            "Bash(gh repo clone*)",
            "Bash(gh pr checkout*)",
        ] {
            assert!(!allow.iter().any(|v| v == bypass), "{bypass} is allowed");
        }
        let agents = String::from_utf8(with.files["AGENTS.md"].clone()).unwrap();
        assert!(agents.starts_with("# demo: agent operating manual"));
        assert!(agents.contains("`wb help --all`"), "{agents}");
        assert!(agents.contains("never `git worktree add`"), "{agents}");
        assert!(agents.contains("/catchup"));
        assert!(!agents.contains("me/"), "{agents}");
        assert!(agents.contains("`wb doctor` shows it"), "{agents}");
        // An agent doesn't pick the user's identity, or push work nobody verified.
        assert!(agents.contains("ask the user for theirs"), "{agents}");
        assert!(agents.contains("if they couldn't run"), "{agents}");
        assert!(agents.contains("**A task, start to finish:**"), "{agents}");
        assert!(agents.contains("Read the plan's file in full"), "{agents}");

        // The session procedures are in AGENTS.md; Claude's commands only point to them.
        for section in ["### Starting", "### Catching up", "### Wrapping up"] {
            assert!(agents.contains(section), "no {section} in AGENTS.md");
        }
        assert!(
            agents.contains("After each commit in a worktree"),
            "{agents}"
        );
        // Wrapping up writes decisions as files, not log entries.
        assert!(agents.contains("`wb new decision \"<title>\"`"), "{agents}");
        assert!(!agents.contains("decisions.md`:"), "{agents}");
        for (command, section) in [("catchup", "Catching up"), ("wrap", "Wrapping up")] {
            let path = format!(".claude/commands/{command}.md");
            let text = String::from_utf8(with.files[&path].clone()).unwrap();
            assert!(text.contains(&format!("\"{section}\"")), "{text}");
            // A custom AGENTS.md may lack the section: the command must say what to do.
            assert!(text.contains("If neither has it"), "{text}");
            assert!(
                text.lines().count() < 20,
                "{path} isn't a thin wrapper:\n{text}"
            );
        }

        let without = template.render(&[], &vars("")).unwrap();
        assert!(!without.files.contains_key("CLAUDE.md"));
        assert!(!without.files.keys().any(|p| p.starts_with(".claude/")));
        let agents = String::from_utf8(without.files["AGENTS.md"].clone()).unwrap();
        assert!(
            !agents.contains("claude"),
            "neutral AGENTS.md mentions claude"
        );
        assert!(!agents.contains("New branches get the prefix"));
        assert!(agents.contains("### Wrapping up"), "{agents}");
        let gitignore = String::from_utf8(without.files[".gitignore"].clone()).unwrap();
        assert!(!gitignore.contains(".claude"));
    }

    #[test]
    fn every_default_type_has_a_scaffold_with_its_type_and_required_fields() {
        let template = Template::load("default").unwrap();
        let rendered = template.render(&[], &vars("")).unwrap();
        let names: Vec<&str> = template.types.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            vec![
                "decision",
                "plan",
                "postmortem",
                "research",
                "runbook",
                "spec"
            ]
        );
        let agents = String::from_utf8(rendered.files["AGENTS.md"].clone()).unwrap();
        for (name, doc_type) in &template.types {
            let scaffold = &rendered.files[&doc_type.scaffold()];
            let text = String::from_utf8(scaffold.clone()).unwrap();
            let fields: serde_json::Map<String, serde_json::Value> = serde_saphyr::from_str(
                text.split("---\n")
                    .nth(1)
                    .unwrap_or_else(|| panic!("{name}: no frontmatter")),
            )
            .unwrap_or_else(|err| panic!("{name}: {err}"));
            assert_eq!(fields["type"], name.as_str(), "{name}");
            for field in &doc_type.required {
                assert!(fields.contains_key(field), "{name} scaffold lacks {field}");
            }
            assert!(text.contains("\n# Title\n"), "{name}: no title heading");
            // AGENTS.md says when to write each type.
            assert!(
                agents.contains(&format!("- **{name}** (`{}/`)", doc_type.dir)),
                "{name}"
            );
        }
    }

    #[test]
    fn the_claude_layer_renders_worktree_files() {
        let template = Template::load("default").unwrap();
        let mut vars = vars("me");
        for (key, value) in [
            ("workspace_root", "/ws"),
            ("repo", "api"),
            ("branch", "me/fix"),
            ("worktree", "worktrees/api/fix"),
            ("created_branch", "me/fix"),
        ] {
            vars.insert(key.to_owned(), toml::Value::from(value));
        }
        let with = template
            .render_worktree(&["claude".to_owned()], &vars)
            .unwrap();
        let pointer = String::from_utf8(with.files["CLAUDE.local.md"].clone()).unwrap();
        assert!(pointer.contains("`/ws/AGENTS.md`"), "{pointer}");
        assert!(pointer.contains("`me/fix`"), "{pointer}");
        // The logging rule, where a worktree session reads it.
        assert!(pointer.contains("After each commit"), "{pointer}");
        let settings: serde_json::Value =
            serde_json::from_slice(&with.files[".claude/settings.local.json"]).unwrap();
        assert_eq!(settings["env"]["WORKBAY_AUTHOR"], "claude");
        for event in ["SessionStart", "Stop", "PreCompact"] {
            assert!(
                settings["hooks"][event][0]["hooks"][0]["command"].is_string(),
                "no {event} hook: {settings}"
            );
        }
        assert!(
            template
                .render_worktree(&[], &vars)
                .unwrap()
                .files
                .is_empty()
        );
        // A session started in the worktree doesn't read the workspace's
        // .claude/settings.json, so the worktree file carries its permissions (and
        // sandbox, with that layer), with paths that mean the workspace: relative rules
        // in the worktree file are relative to the worktree.
        let strings = |value: &serde_json::Value| -> Vec<String> {
            value
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().to_owned())
                .collect()
        };
        for layers in [
            vec!["claude".to_owned()],
            vec!["claude".to_owned(), "claude-sandbox".to_owned()],
        ] {
            let worktree: serde_json::Value = serde_json::from_slice(
                &template.render_worktree(&layers, &vars).unwrap().files[".claude/settings.local.json"],
            )
            .unwrap();
            let workspace: serde_json::Value = serde_json::from_slice(
                &template.render(&layers, &vars).unwrap().files[".claude/settings.json"],
            )
            .unwrap();
            let (mine, theirs) = (&worktree["permissions"], &workspace["permissions"]);
            assert_eq!(mine["ask"], theirs["ask"], "{layers:?}");
            let mut deny = strings(&theirs["deny"]);
            deny.extend([
                "Read(//ws/**/.env)".to_owned(),
                "Read(//ws/**/.env.*)".to_owned(),
            ]);
            let mut mine_deny = strings(&mine["deny"]);
            mine_deny.sort();
            deny.sort();
            assert_eq!(mine_deny, deny, "{layers:?}");
            // The workspace's scripts, not the repo's.
            let mut allow: Vec<String> = strings(&theirs["allow"])
                .into_iter()
                .filter(|rule| !rule.contains("scripts/"))
                .collect();
            // Worktree files are written per machine, so they pre-approve pushing your
            // own branches.
            allow.extend([
                "Bash(git push -u origin me/fix)".to_owned(),
                "Bash(git push origin me/fix)".to_owned(),
                "Bash(git push -u origin me/*)".to_owned(),
                "Bash(git push origin me/*)".to_owned(),
                "Bash(/ws/scripts/*)".to_owned(),
            ]);
            assert_eq!(strings(&mine["allow"]), allow, "{layers:?}");
            assert_eq!(worktree["sandbox"], workspace["sandbox"], "{layers:?}");
        }
        // Valid JSON whatever the workspace path.
        vars.insert(
            "workspace_root".to_owned(),
            toml::Value::from("/odd \"dir\"\\x"),
        );
        let odd: serde_json::Value = serde_json::from_slice(
            &template
                .render_worktree(&["claude".to_owned()], &vars)
                .unwrap()
                .files[".claude/settings.local.json"],
        )
        .unwrap();
        assert!(
            strings(&odd["permissions"]["deny"])
                .contains(&"Read(//odd \"dir\"\\x/**/.env)".to_owned())
        );
    }

    /// Whether a Claude Code permission rule like `Bash(wb repo rm*)` matches `command`:
    /// `*` matches anything, the rest literally.
    fn rule_matches(rule: &str, command: &str) -> bool {
        let Some(pattern) = rule.strip_prefix("Bash(").and_then(|r| r.strip_suffix(')')) else {
            return false;
        };
        let parts: Vec<&str> = pattern.split('*').collect();
        let mut rest = command;
        for (i, part) in parts.iter().enumerate() {
            if i == 0 {
                let Some(after) = rest.strip_prefix(part) else {
                    return false;
                };
                rest = after;
            } else if i == parts.len() - 1 && !part.is_empty() {
                return rest.ends_with(part);
            } else if let Some(at) = rest.find(part) {
                rest = &rest[at + part.len()..];
            } else {
                return false;
            }
        }
        parts.len() > 1 || rest.is_empty()
    }

    #[test]
    fn destructive_wb_commands_ask_in_every_spelling() {
        use clap::CommandFactory as _;

        let cli = crate::cli::Cli::command();
        // Every name and alias of the commands that can delete work, from the CLI itself,
        // so a new alias can't slip past the ask rules.
        let names = |path: &[&str]| -> Vec<String> {
            let mut command = &cli;
            for name in path {
                command = command.find_subcommand(name).unwrap();
            }
            std::iter::once(command.get_name().to_owned())
                .chain(command.get_all_aliases().map(str::to_owned))
                .collect()
        };
        let mut commands = Vec::new();
        for group in names(&["repo"]) {
            for remove in names(&["repo", "remove"]) {
                commands.push(format!("wb {group} {remove} app"));
                commands.push(format!("wb -C /ws {group} {remove} app"));
            }
        }
        for group in names(&["worktree"]) {
            for remove in names(&["worktree", "remove"]) {
                commands.push(format!("wb {group} {remove} app fix --force"));
                commands.push(format!("wb {group} {remove} --force app fix"));
                commands.push(format!("wb -C /ws {group} {remove} app fix --force"));
            }
        }
        commands.push("wb backup".to_owned());
        commands.push("wb -C /ws backup --name x".to_owned());
        // Pushes beyond your own branch: extra refspecs and deletions.
        commands.push("git push origin me/x :main".to_owned());
        commands.push("git push origin me/x --delete main".to_owned());
        commands.push("git push -u origin me/x +main".to_owned());
        commands.push("git push origin me/x -d main".to_owned());
        commands.push("git push origin me/x feature/search".to_owned());
        commands.push("git push -u origin me/x main".to_owned());
        // `-C` is global: clap takes it anywhere, and with its value attached.
        commands.push("wb repo -C /ws rm app".to_owned());
        commands.push("wb -C/ws repo rm app".to_owned());
        commands.push("wb backup -C /ws".to_owned());
        for (path, settings) in [
            (".claude/settings.json", claude_settings(&["claude"])),
            (
                ".claude/settings.local.json",
                serde_json::from_slice(
                    &Template::load("default")
                        .unwrap()
                        .render_worktree(&["claude".to_owned()], &{
                            let mut vars = vars("me");
                            for (key, value) in [
                                ("workspace_root", "/ws"),
                                ("repo", "api"),
                                ("branch", "me/fix"),
                                ("worktree", "worktrees/api/fix"),
                                ("created_branch", "me/fix"),
                            ] {
                                vars.insert(key.to_owned(), toml::Value::from(value));
                            }
                            vars
                        })
                        .unwrap()
                        .files[".claude/settings.local.json"],
                )
                .unwrap(),
            ),
        ] {
            let ask: Vec<&str> = settings["permissions"]["ask"]
                .as_array()
                .unwrap()
                .iter()
                .map(|rule| rule.as_str().unwrap())
                .collect();
            for command in &commands {
                assert!(
                    ask.iter().any(|rule| rule_matches(rule, command)),
                    "{path}: `{command}` doesn't ask"
                );
            }
            // Safe commands still don't ask.
            for command in [
                "wb status",
                "wb worktree rm app fix",
                "wb wt rm app fix",
                "wb repo add https://x/reports.git --why \"for reports\"",
                "wb plan note fix \"rebased; next: run the backup script\"",
                "wb plan note fix \"Fix X-Content-Type header\"",
                "wb plan new \"Re-Check auth\"",
            ] {
                assert!(
                    !ask.iter().any(|rule| rule_matches(rule, command)),
                    "{path}: `{command}` asks"
                );
            }
        }
    }

    #[test]
    fn settings_json_is_valid_without_a_branch_prefix() {
        let template = Template::load("default").unwrap();
        let rendered = template.render(&["claude".to_owned()], &vars("")).unwrap();
        let settings: serde_json::Value =
            serde_json::from_slice(&rendered.files[".claude/settings.json"]).unwrap();
        let allow = settings["permissions"]["allow"].as_array().unwrap();
        assert!(
            !allow
                .iter()
                .any(|v| v.as_str().unwrap().contains("git push"))
        );
    }

    fn claude_settings(layers: &[&str]) -> serde_json::Value {
        let layers: Vec<String> = layers.iter().map(|l| (*l).to_owned()).collect();
        let rendered = Template::load("default")
            .unwrap()
            .render(&layers, &vars("me"))
            .unwrap();
        serde_json::from_slice(&rendered.files[".claude/settings.json"]).unwrap()
    }

    #[test]
    fn the_sandbox_is_opt_in() {
        let settings = claude_settings(&["claude"]);
        assert!(settings.get("sandbox").is_none());
        let ask = settings["permissions"]["ask"].as_array().unwrap();
        assert!(
            !ask.iter()
                .any(|rule| rule.as_str().unwrap().contains("Sandbox"))
        );
    }

    #[test]
    fn the_sandbox_layer_keeps_shell_commands_away_from_credentials() {
        let settings = claude_settings(&["claude", "claude-sandbox"]);
        let sandbox = &settings["sandbox"];
        assert_eq!(sandbox["enabled"], true);
        assert_eq!(sandbox["failIfUnavailable"], true);
        assert_eq!(sandbox["autoAllowBashIfSandboxed"], false);
        let ask = settings["permissions"]["ask"].as_array().unwrap();
        assert!(
            ask.iter()
                .any(|rule| rule == "Bash(dangerouslyDisableSandbox:true)")
        );
        // Claude's own file tools run outside the sandbox, so every path the sandbox hides
        // needs a Read deny rule as well.
        let deny = settings["permissions"]["deny"].as_array().unwrap();
        let denied_reads = sandbox["filesystem"]["denyRead"].as_array().unwrap();
        assert!(denied_reads.iter().any(|path| path == "~/.ssh"));
        for path in denied_reads {
            let path = path.as_str().unwrap();
            let covered = deny.iter().any(|rule| {
                rule == &format!("Read({path})") || rule == &format!("Read({path}/**)")
            });
            assert!(covered, "no Read deny rule for {path}");
        }
    }

    #[test]
    fn unknown_layers_are_rejected() {
        let template = Template::load("default").unwrap();
        let err = template
            .choose_layers(None, &["nope".to_owned()], &[])
            .unwrap_err();
        assert!(err.to_string().contains("has no layer 'nope'"), "{err}");
        let layers = template
            .choose_layers(None, &[], &["claude".to_owned()])
            .unwrap();
        assert_eq!(layers, Vec::<String>::new());
    }

    #[test]
    fn missing_variables_are_errors() {
        let template = Template::load("default").unwrap();
        let err = template.render(&[], &BTreeMap::new()).unwrap_err();
        assert!(format!("{err:#}").contains("undefined"), "{err:#}");
    }

    #[test]
    fn optional_variables_can_be_tested_with_is_defined() {
        let env = environment();
        let template = "{% if team is defined %}team={{ team }}{% else %}no team{% endif %}.\n";
        let without = env
            .render_str(template, render_context(&BTreeMap::new(), &[]))
            .unwrap();
        assert_eq!(without, "no team.\n");
        let vars = BTreeMap::from([("team".to_owned(), toml::Value::from("core"))]);
        assert_eq!(
            env.render_str(template, render_context(&vars, &[]))
                .unwrap(),
            "team=core.\n"
        );
    }

    #[test]
    fn classifier_follows_the_rules() {
        let template = Template::load("default").unwrap();
        let classifier = template.classifier().unwrap();
        assert_eq!(classifier.classify("CLAUDE.md"), FileClass::Managed);
        assert_eq!(classifier.classify("repos/.gitkeep"), FileClass::Managed);
        assert_eq!(
            classifier.classify(".claude/commands/wrap.md"),
            FileClass::Managed
        );
        assert_eq!(
            classifier.classify(".claude/settings.json"),
            FileClass::Merge
        );
        assert_eq!(classifier.classify("AGENTS.md"), FileClass::Owned);
        assert_eq!(classifier.classify("docs/CLAUDE.md"), FileClass::Owned);
    }
}
