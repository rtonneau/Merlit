//! The Collections, server side: `collections.toml` of the Data root (ADR 0022), read and edited through
//! the core's model (`merlit_core::collections`, which holds the file format and the rules of each edit).
//! An edit changes this file only, so it runs under a live Ingest run or Batch too. The rename of a tag
//! or an author rewrites the saved filters that use it ([`rename_in_filters`]), with its other files.
//!
//! The file is never lost: an edit of a file that cannot be read is refused whole, and [`write`] puts a
//! temporary file in its place, so a save that fails leaves the old one.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use axum::{
    extract::{Path as UrlPath, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use merlit_core::collections::{self, Collection, Collections, Content, EditError, Filters, FILE};
use merlit_core::{papers, tags};
use serde::Deserialize;

use crate::dto::{self, CollectionGone, CollectionKind, CollectionList, CollectionSaved, CollectionView};
use crate::source::DiskSource;
use crate::{confirm, error, link, locked, AppState};

/// Why a request is refused, or failed: its status and its reason.
pub type Fault = (StatusCode, String);

/// The entries of the Side bar that are no Collection.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FixedEntry {
    All,
    Recent,
    Uncollected,
}

/// The Collections of the Data root, none without a file; the reasons when the file is unusable.
pub fn load(root: &Path) -> Result<Collections, Fault> {
    collections::load(&DiskSource::new(root)).map_err(|why| {
        (StatusCode::UNPROCESSABLE_ENTITY, format!("{FILE} cannot be used ({}); fix the file by hand", why.join("; ")))
    })
}

/// Replace `collections.toml` by `bytes`, through a temporary file beside it and a rename: on any
/// failure the old file stays as it was.
pub fn write(root: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = root.join(format!(".{FILE}.tmp"));
    let put = |mut file: File| file.write_all(bytes).and_then(|()| file.sync_all());
    let done = File::create(&tmp).and_then(put).and_then(|()| fs::rename(&tmp, root.join(FILE)));
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

fn library(root: &Path) -> Vec<papers::Paper> {
    papers::scan(&DiskSource::new(root)).papers
}

fn recently_added(library: &[papers::Paper]) -> Vec<String> {
    // the cards hold local dates
    collections::recently_added(library, &chrono::Local::now().format("%Y-%m-%d").to_string())
}

fn folders(library: Vec<papers::Paper>) -> Vec<String> {
    library.into_iter().map(|p| p.folder).collect()
}

fn unknown_collection(id: &str) -> Fault {
    edit_fault(EditError::Unknown(id.into()))
}

fn edit_fault(e: EditError) -> Fault {
    let status = match e {
        EditError::Unknown(_) => StatusCode::NOT_FOUND,
        EditError::Refused(_) => StatusCode::UNPROCESSABLE_ENTITY,
    };
    (status, e.to_string())
}

/// The papers a search is limited to: those a Collection or a fixed entry shows; None without either.
pub fn search_scope(
    root: &Path,
    collection: Option<&str>,
    entry: Option<FixedEntry>,
) -> Result<Option<HashSet<String>>, Fault> {
    let shown = match (collection, entry) {
        (None, None) => return Ok(None),
        (Some(_), Some(_)) => return Err((StatusCode::BAD_REQUEST, "give a collection or an entry, not both".into())),
        (Some(id), None) => load(root)?.papers_of(id, &library(root)).ok_or_else(|| unknown_collection(id))?,
        (None, Some(FixedEntry::All)) => folders(library(root)),
        (None, Some(FixedEntry::Recent)) => recently_added(&library(root)),
        (None, Some(FixedEntry::Uncollected)) => load(root)?.not_in_any(&library(root)),
    };
    Ok(Some(shown.into_iter().collect()))
}

fn listing(root: &Path) -> Result<CollectionList, Fault> {
    let collections = load(root)?;
    let library = library(root);
    let tags = tags::load(&DiskSource::new(root));
    // An empty tag list is a missing or malformed tags.toml (the last tag cannot be removed): it says
    // nothing about one tag.
    let tag_missing =
        |f: &Filters| !tags.is_empty() && f.tag.as_ref().is_some_and(|tag| tags.iter().all(|(name, _)| name != tag));
    let view = |c: &Collection| {
        let (kind, own, filters) = match &c.content {
            Content::Papers(own) => (CollectionKind::Picked, own.clone(), None),
            Content::Filters(f) => (CollectionKind::Smart, vec![], Some(f.clone())),
        };
        CollectionView {
            id: c.id.clone(),
            name: c.name.clone(),
            parent: c.parent.clone(),
            kind,
            tag_missing: filters.as_ref().is_some_and(tag_missing),
            filters,
            own,
            papers: collections.papers_of(&c.id, &library).unwrap_or_default(),
        }
    };
    Ok(CollectionList {
        collections: collections.list().iter().map(view).collect(),
        uncollected: collections.not_in_any(&library),
        recent: recently_added(&library),
        all: folders(library),
    })
}

/// The Collections and the fixed entries, each with the papers it shows.
pub async fn list(State(st): State<AppState>) -> Response {
    match tokio::task::spawn_blocking(move || listing(&st.root)).await {
        Ok(Ok(list)) => dto::sorted(&list).into_response(),
        Ok(Err((status, why))) => error(status, why),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// The text of `collections.toml` for `all`, checked to read back the same.
fn text_of(all: &Collections) -> Result<String, Fault> {
    let text = all.dump();
    if collections::parse(&text).as_ref() != Ok(all) {
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("internal: {FILE} does not read back as intended; nothing was saved"),
        ));
    }
    Ok(text)
}

/// `collections.toml` as a rename changes it: its bytes before and after.
pub struct FileEdit {
    pub before: Vec<u8>,
    pub after: Vec<u8>,
}

/// What a rename writes to `collections.toml`, without writing it: `rename` puts the new name in the
/// filters of one Smart collection. None when that changes no filter.
pub fn rename_in_filters(root: &Path, rename: impl Fn(&mut Filters)) -> Result<Option<FileEdit>, Fault> {
    let before = load(root)?;
    let mut after = before.clone();
    for c in before.list() {
        if let Content::Filters(filters) = &c.content {
            let mut filters = filters.clone();
            rename(&mut filters);
            after.set_filters(&c.id, filters).map_err(edit_fault)?;
        }
    }
    if after == before {
        return Ok(None);
    }
    let bytes = fs::read(root.join(FILE))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("cannot read {FILE}: {e}")))?;
    Ok(Some(FileEdit { before: bytes, after: text_of(&after)?.into_bytes() }))
}

/// What an edit answers: the id of the Collection it is about, and what it did to it, for the activity
/// list and the tabs' notice when an agent made it.
type Edited = (String, String);

/// Run one edit on the Collections of the file, then save them.
fn apply(root: &Path, op: impl FnOnce(&Path, &mut Collections) -> Result<Edited, Fault>) -> Result<Edited, Fault> {
    let before = load(root)?;
    let mut after = before.clone();
    let edited = op(root, &mut after)?;
    if after != before {
        write(root, text_of(&after)?.as_bytes())
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("cannot save {FILE}: {e}; it stays as it was")))?;
    }
    Ok(edited)
}

/// Run one edit (the write lock held: see `locked`) and answer with the id of its Collection.
fn edit_locked(
    st: &AppState,
    ok: StatusCode,
    op: impl FnOnce(&Path, &mut Collections) -> Result<Edited, Fault>,
) -> Response {
    match apply(&st.root, op) {
        Ok((id, what)) => link::noted((ok, dto::sorted(&CollectionSaved { id })).into_response(), what),
        Err((status, why)) => error(status, why),
    }
}

/// Run one edit under the write lock, then answer with the id of its Collection.
async fn edit(
    st: AppState,
    ok: StatusCode,
    op: impl FnOnce(&Path, &mut Collections) -> Result<Edited, Fault> + Send + 'static,
) -> Response {
    locked(st, move |st| edit_locked(st, ok, op)).await
}

/// Why a name and filters an agent gives are refused: a character the Dashboard does not show.
fn hidden_in(name: Option<&str>, filters: Option<&Filters>) -> Option<String> {
    let filter = |of: fn(&Filters) -> &Option<String>| filters.and_then(|f| of(f).as_deref());
    [("name", name), ("tag", filter(|f| &f.tag)), ("author", filter(|f| &f.author)), ("text", filter(|f| &f.text))]
        .into_iter()
        .find_map(|(what, text)| confirm::unseen(what, text?, &[]).err())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateBody {
    name: String,
    parent: Option<String>,
    /// Set: a Smart collection.
    filters: Option<Filters>,
}

/// Create a Collection, the last one of its parent.
pub async fn create(State(st): State<AppState>, headers: HeaderMap, Json(body): Json<CreateBody>) -> Response {
    if let Some(why) = hidden_in(Some(&body.name), body.filters.as_ref()).filter(|_| link::is_agent(&headers)) {
        return error(StatusCode::FORBIDDEN, why);
    }
    edit(st, StatusCode::CREATED, move |_, all| {
        let stamp = chrono::Local::now().format("c%Y%m%d-%H%M%S%3f").to_string();
        let mut id = stamp.clone();
        let mut n = 1;
        while all.get(&id).is_some() {
            n += 1;
            id = format!("{stamp}-{n}");
        }
        let content = body.filters.map_or_else(|| Content::Papers(vec![]), Content::Filters);
        all.create(Collection { id: id.clone(), name: body.name, parent: body.parent, content }).map_err(edit_fault)?;
        let what = name_of(all, &id);
        Ok((id, what))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoveTo {
    /// null or absent: the top level.
    parent: Option<String>,
    /// Among the others there, from 0; absent: the last.
    position: Option<usize>,
}

/// What to change; an absent field stays as it is.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeBody {
    name: Option<String>,
    #[serde(rename = "move")]
    move_to: Option<MoveTo>,
    filters: Option<Filters>,
}

/// The name of a Collection, quoted, for the line on what an edit did.
fn name_of(all: &Collections, id: &str) -> String {
    all.get(id).map(|c| format!("'{}'", c.name)).unwrap_or_default()
}

/// Rename a Collection, move it, or replace the filters of a Smart one: all that is asked, or nothing.
/// An agent may only rename it.
pub async fn change(
    State(st): State<AppState>,
    UrlPath(id): UrlPath<String>,
    headers: HeaderMap,
    Json(body): Json<ChangeBody>,
) -> Response {
    if link::is_agent(&headers) {
        let why = if body.move_to.is_some() {
            Some(link::COLLECTION_MOVE_REASON.to_string())
        } else if body.filters.is_some() {
            Some(link::COLLECTION_FILTERS_REASON.to_string())
        } else {
            hidden_in(body.name.as_deref(), None)
        };
        if let Some(why) = why {
            return error(StatusCode::FORBIDDEN, why);
        }
    }
    edit(st, StatusCode::OK, move |_, all| {
        if all.get(&id).is_none() {
            return Err(unknown_collection(&id));
        }
        let was = name_of(all, &id);
        if let Some(name) = &body.name {
            all.rename(&id, name).map_err(edit_fault)?;
        }
        if let Some(to) = &body.move_to {
            all.move_to(&id, to.parent.as_deref(), to.position.unwrap_or(usize::MAX)).map_err(edit_fault)?;
        }
        if let Some(filters) = body.filters {
            all.set_filters(&id, filters).map_err(edit_fault)?;
        }
        let what = format!("{was} is now {}", name_of(all, &id));
        Ok((id, what))
    })
    .await
}

/// What the delete of a Collection takes away: itself, then everything inside it.
pub fn preview_delete(root: &Path, id: &str) -> Result<Vec<CollectionGone>, Fault> {
    let all = load(root)?;
    let asked = all.get(id).ok_or_else(|| unknown_collection(id))?;
    let gone = |c: &Collection| CollectionGone {
        name: c.name.clone(),
        papers: match &c.content {
            Content::Papers(own) => Some(own.len()),
            Content::Filters(_) => None,
        },
        parent: c.parent.as_deref().and_then(|p| all.get(p)).map(|p| p.name.clone()),
    };
    Ok(std::iter::once(asked).chain(all.inside(id)).map(gone).collect())
}

/// Delete a Collection and everything inside it (the write lock held: see `locked`); the papers stay.
pub fn delete_locked(st: &AppState, id: &str) -> Response {
    edit_locked(st, StatusCode::OK, |_, all| {
        let what = name_of(all, id);
        all.delete(id).map_err(edit_fault)?;
        Ok((id.to_string(), what))
    })
}

/// Delete a Collection and everything inside it. An agent asks for it with a Confirm request.
pub async fn delete(State(st): State<AppState>, UrlPath(id): UrlPath<String>) -> Response {
    locked(st, move |st| delete_locked(st, &id)).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PapersBody {
    /// Paper folders.
    papers: Vec<String>,
}

/// 404 naming the first of `papers` that `known` does not say is a paper.
fn check_papers(papers: &[String], known: impl Fn(&String) -> bool) -> Result<(), Fault> {
    match papers.iter().find(|p| !known(p)) {
        Some(folder) => Err((StatusCode::NOT_FOUND, format!("no paper of the base has the folder '{folder}'"))),
        None => Ok(()),
    }
}

/// Add papers to a hand-picked Collection, once each.
pub async fn add_papers(
    State(st): State<AppState>,
    UrlPath(id): UrlPath<String>,
    Json(body): Json<PapersBody>,
) -> Response {
    edit(st, StatusCode::OK, move |root, all| {
        all.add_papers(&id, &body.papers).map_err(edit_fault)?;
        let library = folders(library(root));
        check_papers(&body.papers, |p| library.contains(p))?;
        let what = format!("{} ({})", name_of(all, &id), body.papers.join(", "));
        Ok((id, what))
    })
    .await
}

/// Remove papers from the hand-picked Collection that holds them, also one that left the base.
pub async fn remove_papers(
    State(st): State<AppState>,
    UrlPath(id): UrlPath<String>,
    Json(body): Json<PapersBody>,
) -> Response {
    edit(st, StatusCode::OK, move |root, all| {
        let library = folders(library(root));
        let held =
            |p: &String| all.list().iter().any(|c| matches!(&c.content, Content::Papers(own) if own.contains(p)));
        check_papers(&body.papers, |p| library.contains(p) || held(p))?;
        all.remove_papers(&id, &body.papers).map_err(edit_fault)?;
        let what = format!("{} ({})", name_of(all, &id), body.papers.join(", "));
        Ok((id, what))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::tests::{base, get_, json_, send, snapshot};
    use axum::Router;
    use serde_json::{json, Value};

    const T: &str = "2099_T_p";
    const U: &str = "2098_U_q";

    /// The app on `base`, whose `collections.toml` has one Collection, `one`, with the paper T.
    fn bed(name: &str) -> (std::path::PathBuf, Router) {
        let root = base(&format!("collections-{name}"));
        (root.clone(), crate::app(root))
    }

    async fn ask(app: &Router, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
        send(app, json_(method, uri, Some(body), false)).await
    }

    /// Create a Collection and give its id.
    async fn made(app: &Router, body: Value) -> String {
        let (st, v) = ask(app, "POST", "/api/collections", body).await;
        assert_eq!(st, StatusCode::CREATED, "{v}");
        v["id"].as_str().unwrap().to_string()
    }

    async fn listed(app: &Router) -> Value {
        let (st, v) = send(app, get_("/api/collections")).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        v
    }

    fn one<'a>(list: &'a Value, id: &str) -> &'a Value {
        list["collections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == id)
            .unwrap_or_else(|| panic!("{id} in {list}"))
    }

    /// The names of the Collections, in file order.
    fn names(list: &Value) -> Vec<&str> {
        list["collections"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect()
    }

    #[tokio::test]
    async fn every_edit_is_saved_and_listed_and_changes_no_other_file() {
        let (root, app) = bed("edits");
        let others = |root: &Path| {
            let mut files = snapshot(root);
            files.remove(&root.join(FILE));
            files
        };
        let before = others(&root);
        let outer = made(&app, json!({ "name": " Outer " })).await;
        let smart =
            made(&app, json!({ "name": "Smart", "parent": outer, "filters": { "tag": "flash", "year": 2098 } })).await;
        assert_ne!(outer, smart);

        let (st, v) =
            ask(&app, "POST", &format!("/api/collections/{outer}/papers/add"), json!({ "papers": [U, T, U] })).await;
        assert_eq!((st, &v), (StatusCode::OK, &json!({ "id": outer })));
        let list = listed(&app).await;
        assert_eq!(names(&list), ["One", "Outer", "Smart"]);
        assert_eq!(
            *one(&list, &outer),
            json!({ "id": outer, "name": "Outer", "parent": null, "kind": "picked", "filters": null, "own": [U, T], "papers": [U, T], "tag_missing": false })
        );
        assert_eq!(
            *one(&list, &smart),
            json!({ "id": smart, "name": "Smart", "parent": outer, "kind": "smart", "filters": { "tag": "flash", "author": null, "year": 2098, "text": null }, "own": [], "papers": [U], "tag_missing": false })
        );

        // one request renames, moves and sets the filters
        let (st, v) = ask(
            &app,
            "PUT",
            &format!("/api/collections/{smart}"),
            json!({ "name": "First", "move": { "position": 0 }, "filters": { "text": "2099" } }),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{v}");
        let list = listed(&app).await;
        assert_eq!(names(&list), ["First", "One", "Outer"]);
        assert_eq!((&one(&list, &smart)["parent"], &one(&list, &smart)["papers"]), (&Value::Null, &json!([T])));
        // no position: the last one there
        ask(&app, "PUT", "/api/collections/one", json!({ "move": { "parent": outer } })).await;
        assert_eq!(one(&listed(&app).await, "one")["parent"], outer);

        let (st, _) =
            ask(&app, "POST", &format!("/api/collections/{outer}/papers/remove"), json!({ "papers": [U] })).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(one(&listed(&app).await, &outer)["own"], json!([T]));

        let (st, _) = send(&app, json_("DELETE", &format!("/api/collections/{outer}"), None, false)).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(names(&listed(&app).await), ["First"], "`one` was inside it");
        assert_eq!(others(&root), before, "an edit changed another file, or left its temporary one");
        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn the_fixed_entries_list_their_papers() {
        let (root, app) = bed("fixed");
        let card = root.join("papers").join(U).join("card.md");
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        fs::write(&card, fs::read_to_string(&card).unwrap().replace("2026-11-20", &today)).unwrap();
        let old = root.join("papers").join(T).join("card.md");
        fs::write(&old, fs::read_to_string(&old).unwrap().replace("2026-11-20", "2001-01-01")).unwrap();
        let list = listed(&app).await;
        assert_eq!((&list["all"], &list["recent"], &list["uncollected"]), (&json!([U, T]), &json!([U]), &json!([U])));
        // a base with no file has no Collection
        fs::remove_file(root.join(FILE)).unwrap();
        let list = listed(&app).await;
        assert_eq!((&list["collections"], &list["uncollected"]), (&json!([]), &json!([U, T])));
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Removed tag is said
    #[tokio::test]
    async fn a_removed_tag_is_marked_on_the_smart_collection_that_uses_it() {
        let (root, app) = bed("tag");
        let spare = made(&app, json!({ "name": "Spare", "filters": { "tag": "spare" } })).await;
        let flash = made(&app, json!({ "name": "Flash", "filters": { "tag": "flash" } })).await;
        assert_eq!(one(&listed(&app).await, &spare)["tag_missing"], false);
        let file = fs::read(root.join(FILE)).unwrap();
        let (st, v) = send(&app, json_("DELETE", "/api/tags/spare", None, false)).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(fs::read(root.join(FILE)).unwrap(), file, "a removal leaves the saved filters");
        let list = listed(&app).await;
        assert_eq!(
            (&one(&list, &spare)["tag_missing"], &one(&list, &flash)["tag_missing"]),
            (&json!(true), &json!(false))
        );
        // a tag list that cannot be read says nothing about a tag
        fs::write(root.join("tags.toml"), "[tags\n").unwrap();
        assert_eq!(one(&listed(&app).await, &spare)["tag_missing"], false);
        let _ = fs::remove_dir_all(&root);
    }

    /// The renames and merge that change a saved filter: the request, and a Smart collection that uses the name.
    fn renames() -> [(&'static str, Value, Value); 3] {
        [
            (
                "/api/tags/pfas",
                json!({ "name": "pfoa" }),
                json!({ "tag": "pfas", "author": "Other B.", "year": 2099, "text": "2099" }),
            ),
            ("/api/authors/Other%20B.", json!({ "name": "New N." }), json!({ "author": "Other B.", "tag": "pfas" })),
            ("/api/authors/Other%20B.", json!({ "name": "Author A.", "merge": true }), json!({ "author": "Other B." })),
        ]
    }

    // scenario: dashboard/Rename reaches the saved filters
    #[tokio::test]
    async fn a_rename_or_merge_rewrites_the_saved_filters_that_use_the_name() {
        for (i, (uri, body, filters)) in renames().into_iter().enumerate() {
            let (root, app) = bed(&format!("rename-{i}"));
            let smart = made(&app, json!({ "name": "S", "filters": filters })).await;
            let other = made(
                &app,
                json!({ "name": "O", "filters": { "tag": "flash", "author": "Author A.", "text": "Other B. pfas" } }),
            )
            .await;
            let before = listed(&app).await;
            assert_eq!(one(&before, &smart)["papers"], json!([T]));
            let (st, v) = ask(&app, "PUT", uri, body.clone()).await;
            assert_eq!(st, StatusCode::OK, "{v}");
            let after = listed(&app).await;
            let field = if uri.contains("tags") { "tag" } else { "author" };
            let mut want = one(&before, &smart)["filters"].clone();
            want[field] = body["name"].clone();
            assert_eq!(one(&after, &smart)["filters"], want);
            assert!(one(&after, &smart)["papers"].as_array().unwrap().contains(&json!(T)), "{after}");
            for id in ["one", other.as_str()] {
                assert_eq!(one(&after, id), one(&before, id));
            }
            let _ = fs::remove_dir_all(&root);
        }
    }

    // scenario: dashboard/Rename reaches the saved filters
    // scenario: dashboard/Collections file is never lost
    #[tokio::test]
    async fn a_rename_that_fails_puts_the_file_back_and_never_writes_it_in_place() {
        for (i, (uri, body, filters)) in renames().into_iter().enumerate() {
            let (root, app) = bed(&format!("rename-fails-{i}"));
            made(&app, json!({ "name": "S", "filters": filters })).await;
            let file = root.join(FILE);
            // bytes that Merlit does not write itself
            let old = [fs::read(&file).unwrap(), b"# by hand\r\n".to_vec()].concat();
            fs::write(&file, &old).unwrap();
            let before = snapshot(&root);

            // the save of the file fails: a folder where the temporary file goes
            let tmp = root.join(format!(".{FILE}.tmp"));
            fs::create_dir(&tmp).unwrap();
            let (st, v) = ask(&app, "PUT", uri, body.clone()).await;
            assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR, "{v}");
            assert!(v["error"].as_str().unwrap().contains(FILE), "{v}");
            fs::remove_dir(&tmp).unwrap();
            assert_eq!(snapshot(&root), before);

            // the rebuild fails after it. A second link to a file follows a write in place, but not a
            // file that took its place
            let (old_link, new_link) = (root.join("old.link"), root.join("new.link"));
            fs::hard_link(&file, &old_link).unwrap();
            crate::cardmeta::stub_build(&root, |root, _, _| {
                fs::hard_link(root.join(FILE), root.join("new.link")).unwrap();
                1
            });
            let (st, v) = ask(&app, "PUT", uri, body.clone()).await;
            assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR, "{v}");
            assert_eq!(fs::read(&old_link).unwrap(), old, "saved in place");
            let new = collections::parse(&fs::read_to_string(&new_link).unwrap()).unwrap();
            let Content::Filters(f) = &new.list()[1].content else { panic!("{new:?}") };
            let name = body["name"].as_str();
            assert!(f.tag.as_deref() == name || f.author.as_deref() == name, "put back in place, or not saved: {f:?}");
            fs::remove_file(&old_link).unwrap();
            fs::remove_file(&new_link).unwrap();
            assert_eq!(snapshot(&root), before);
            let _ = fs::remove_dir_all(&root);
        }
    }

    #[tokio::test]
    async fn an_unreadable_file_refuses_a_rename_or_merge_but_no_other_edit() {
        let (root, app) = bed("rename-unreadable");
        fs::write(root.join(FILE), "[[collections]\n").unwrap();
        let before = snapshot(&root);
        for (uri, body, _) in renames() {
            let (st, v) = ask(&app, "PUT", uri, body).await;
            assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
            let error = v["error"].as_str().unwrap();
            assert!(error.contains(FILE) && error.contains("not valid TOML"), "{error}");
        }
        assert_eq!(snapshot(&root), before);
        for (method, uri, body) in [
            ("PUT", "/api/tags/pfas", json!({ "description": "x" })),
            ("PUT", "/api/authors/Other%20B.", json!({ "email": "o@example.org" })),
            ("DELETE", "/api/tags/pfas", Value::Null),
        ] {
            let (st, v) = ask(&app, method, uri, body).await;
            assert_eq!(st, StatusCode::OK, "{method} {uri}: {v}");
        }
        assert_eq!(fs::read(root.join(FILE)).unwrap(), before[&root.join(FILE)]);
        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn a_refusal_gives_its_reason_and_an_unknown_collection_or_paper_is_a_404() {
        let (root, app) = bed("refusals");
        let smart = made(&app, json!({ "name": "Smart", "filters": { "year": 2099 } })).await;
        let before = snapshot(&root);
        let smart_papers = format!("/api/collections/{smart}/papers/add");
        for (method, uri, body, status, why) in [
            ("POST", "/api/collections", json!({ "name": " " }), 422, "needs a name"),
            ("POST", "/api/collections", json!({ "name": "x", "filters": {} }), 422, "at least one filter"),
            ("POST", "/api/collections", json!({ "name": "x", "parent": smart }), 422, "is a smart collection"),
            ("POST", "/api/collections", json!({ "name": "x", "parent": "nope" }), 404, "'nope'"),
            ("PUT", "/api/collections/nope", json!({}), 404, "'nope'"),
            ("PUT", "/api/collections/one", json!({ "move": { "parent": "one" } }), 422, "cannot be moved into itself"),
            // nothing of a request is saved when a part of it is refused
            (
                "PUT",
                "/api/collections/one",
                json!({ "name": "Renamed", "filters": { "year": 1 } }),
                422,
                "is not a smart collection",
            ),
            ("DELETE", "/api/collections/nope", Value::Null, 404, "'nope'"),
            ("POST", "/api/collections/nope/papers/add", json!({ "papers": [T] }), 404, "'nope'"),
            ("POST", "/api/collections/one/papers/add", json!({ "papers": [U, "nope"] }), 404, "the folder 'nope'"),
            ("POST", smart_papers.as_str(), json!({ "papers": [T] }), 422, "is a smart collection"),
            ("POST", "/api/collections/nope/papers/remove", json!({ "papers": [T] }), 404, "'nope'"),
            ("POST", "/api/collections/one/papers/remove", json!({ "papers": ["nope"] }), 404, "the folder 'nope'"),
            ("POST", "/api/collections/one/papers/remove", json!({ "papers": [T, U] }), 422, "is not in 'One'"),
        ] {
            let (st, v) = ask(&app, method, uri, body).await;
            assert_eq!(st.as_u16(), status, "{method} {uri}: {v}");
            assert!(v["error"].as_str().unwrap().contains(why), "{method} {uri}: {v}");
        }
        assert_eq!(snapshot(&root), before);
        // a paper that left the base can still be taken out of its Collection
        fs::remove_dir_all(root.join("papers").join(T)).unwrap();
        let (st, v) = ask(&app, "POST", "/api/collections/one/papers/remove", json!({ "papers": [T] })).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Collections change under a live run
    #[tokio::test]
    async fn edits_are_saved_while_an_ingest_run_or_a_batch_is_live() {
        let (root, app) = bed("live");
        fs::write(merlit_cli::ingest::state_file(&root, "ingest.lock"), "x").unwrap();
        let batch = merlit_cli::lock::take(&root, "Batch").unwrap();
        made(&app, json!({ "name": "Under a run" })).await;
        assert_eq!(names(&listed(&app).await), ["One", "Under a run"]);
        drop(batch);
        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn edits_at_the_same_time_are_all_kept() {
        let (root, app) = bed("together");
        // an edit waits for the write lock
        let edits: Vec<_> = (0..12)
            .map(|i| {
                tokio::spawn({
                    let app = app.clone();
                    async move { made(&app, json!({ "name": format!("C{i}") })).await }
                })
            })
            .collect();
        let mut ids = HashSet::new();
        for e in edits {
            ids.insert(e.await.unwrap());
        }
        assert_eq!(ids.len(), 12, "each has its own id");
        assert_eq!(listed(&app).await["collections"].as_array().unwrap().len(), 13);
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Collections file is never lost
    #[tokio::test]
    async fn an_unreadable_file_refuses_every_request_and_stays_as_it_was() {
        let (root, app) = bed("unreadable");
        for (bad, why) in [
            (
                &b"[[collections]]\nid = \"one\"\nname = \"One\"\npapers = []\nfilters = {year = 1}\n"[..],
                "it has both papers and filters",
            ),
            (b"[[collections]\r\n", "not valid TOML"),
            (b"# \xff", "not UTF-8"),
        ] {
            fs::write(root.join(FILE), bad).unwrap();
            let before = snapshot(&root);
            for (method, uri, body) in [
                ("GET", "/api/collections", None),
                ("GET", "/api/search?q=First&collection=one", None),
                ("POST", "/api/collections", Some(json!({ "name": "x" }))),
                ("PUT", "/api/collections/one", Some(json!({ "name": "x" }))),
                ("DELETE", "/api/collections/one", None),
                ("POST", "/api/collections/one/papers/add", Some(json!({ "papers": [U] }))),
                ("POST", "/api/collections/one/papers/remove", Some(json!({ "papers": [T] }))),
            ] {
                let (st, v) = send(&app, json_(method, uri, body, false)).await;
                assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{method} {uri}: {v}");
                let error = v["error"].as_str().unwrap();
                assert!(error.contains(why) && error.contains(FILE), "{method} {uri}: {error}");
            }
            assert_eq!(snapshot(&root), before);
        }
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Collections file is never lost
    #[tokio::test]
    async fn a_save_that_fails_leaves_the_file_as_it_was() {
        let (root, app) = bed("failed-save");
        let before = snapshot(&root);
        // a folder where the temporary file goes
        let tmp = root.join(format!(".{FILE}.tmp"));
        fs::create_dir(&tmp).unwrap();
        let (st, v) = ask(&app, "PUT", "/api/collections/one", json!({ "name": "x" })).await;
        assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(v["error"].as_str().unwrap().contains("cannot save collections.toml"), "{v}");
        fs::remove_dir(&tmp).unwrap();
        assert_eq!(snapshot(&root), before);
        // the temporary file cannot take the place of the file: it goes
        fs::remove_file(root.join(FILE)).unwrap();
        fs::create_dir_all(root.join(FILE).join("x")).unwrap();
        assert!(write(&root, b"x").is_err());
        assert!(!tmp.exists());
        let _ = fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Open collection limits the search
    #[tokio::test]
    async fn a_search_is_limited_to_a_collection_or_a_fixed_entry() {
        let (root, app) = bed("search");
        fs::create_dir_all(root.join("notes")).unwrap();
        fs::write(root.join("notes/n.md"), "flash\n").unwrap();
        for folder in [T, U] {
            fs::write(root.join("papers").join(folder).join(format!("{folder}.lite.md")), "flash flash\n").unwrap();
        }
        // indexed at start
        let app = {
            drop(app);
            crate::app(root.clone())
        };
        let found = |uri: String| {
            let app = app.clone();
            async move {
                let (st, v) = send(&app, get_(&uri)).await;
                assert_eq!(st, StatusCode::OK, "{uri}: {v}");
                let papers: std::collections::BTreeSet<String> = v["hits"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|h| h["paper"].as_str().unwrap_or("note").to_string())
                    .collect();
                (v["total"].as_u64().unwrap(), papers.into_iter().collect::<Vec<_>>())
            }
        };
        let of = |papers: &[&str]| papers.iter().map(|p| p.to_string()).collect::<Vec<_>>();
        // each card holds the word once, as a tag
        let (total, papers) = found("/api/search?q=flash".into()).await;
        assert_eq!((total, papers), (7, of(&[U, T, "note"])));
        // the first hits of the index are of the other paper: the limit comes after
        assert_eq!(found("/api/search?q=flash&limit=1&collection=one".into()).await, (3, of(&[T])));
        assert_eq!(found("/api/search?q=flash&entry=uncollected".into()).await, (3, of(&[U])));
        assert_eq!(found("/api/search?q=flash&entry=all".into()).await, (6, of(&[U, T])));
        let smart = made(&app, json!({ "name": "S", "filters": { "year": 2098 } })).await;
        assert_eq!(found(format!("/api/search?q=flash&collection={smart}")).await, (3, of(&[U])));
        let empty = made(&app, json!({ "name": "E" })).await;
        assert_eq!(found(format!("/api/search?q=flash&collection={empty}")).await, (0, vec![]));

        let (st, v) = send(&app, get_("/api/search?q=flash&collection=nope")).await;
        assert_eq!((st, &v["error"]), (StatusCode::NOT_FOUND, &json!("no collection has the id 'nope'")));
        for bad in ["collection=one&entry=all", "entry=nope"] {
            assert_eq!(
                send(&app, get_(&format!("/api/search?q=flash&{bad}"))).await.0,
                StatusCode::BAD_REQUEST,
                "{bad}"
            );
        }
        let _ = fs::remove_dir_all(&root);
    }
}
