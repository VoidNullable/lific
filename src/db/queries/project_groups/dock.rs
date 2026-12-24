//! The dock's shortcuts: the projects each user pins, in their own order.
//!
//! A `user_docks` row records that the user has edited their dock. Without
//! one there are no saved pins (`None`) and the dock shows the first
//! [`FIRST_USE_PINS`] projects in sidebar order, so the first edit starts
//! from those. Once saved, the list is the user's own, empty or not, and it
//! stays saved when its last project is unpinned or deleted.
//!
//! Each edit pins or unpins one project in what is stored. A client never
//! sends its whole list, so two tabs editing different projects keep both
//! edits. Like folder membership, a pin outlives access to its project: it
//! is left out of every answer while the caller can't see the project, and
//! is back in its place if access returns.

use rusqlite::{Connection, params};

use crate::db::models::{DockPinChange, SidebarItem};
use crate::error::LificError;

use super::super::savepoint;
use super::{Tree, Visible};

/// Projects an unedited dock shows, as the web client does.
const FIRST_USE_PINS: usize = 4;

/// No rows means first use. The outer join retains a row for a saved dock
/// even when its last pin has been deleted.
pub(super) fn visible_pins(
    conn: &Connection,
    user_id: i64,
    visible: &Visible,
) -> Result<Option<Vec<i64>>, LificError> {
    let mut stmt = conn.prepare_cached(
        "SELECT p.project_id
         FROM user_docks d
         LEFT JOIN user_dock_pins p ON p.user_id = d.user_id
         WHERE d.user_id = ?1
         ORDER BY p.sort_order, p.project_id",
    )?;
    let mut rows = stmt.query([user_id])?;
    let mut pins = None;
    while let Some(row) = rows.next()? {
        let ids = pins.get_or_insert_with(Vec::new);
        if let Some(id) = row.get::<_, Option<i64>>(0)?
            && visible.as_ref().is_none_or(|allowed| allowed.contains(&id))
        {
            ids.push(id);
        }
    }
    Ok(pins)
}

/// The dock before its first edit: the first [`FIRST_USE_PINS`] projects the
/// caller can see, depth-first through folders as the sidebar lists them.
fn first_use(tree: &Tree) -> impl Iterator<Item = i64> {
    tree.walk()
        .into_iter()
        .filter_map(|(item, _, _)| match item {
            SidebarItem::Project { id } => Some(id),
            SidebarItem::Folder { .. } => None,
        })
        .take(FIRST_USE_PINS)
}

/// Save a first dock holding `pins`, in order.
fn create(
    conn: &Connection,
    user_id: i64,
    pins: impl Iterator<Item = i64>,
) -> Result<(), LificError> {
    conn.execute(
        "INSERT INTO user_docks (user_id) VALUES (?1)",
        params![user_id],
    )?;
    let mut stmt = conn.prepare_cached(
        "INSERT INTO user_dock_pins (user_id, project_id, sort_order) VALUES (?1, ?2, ?3)",
    )?;
    for (rank, id) in pins.enumerate() {
        stmt.execute(params![user_id, id, rank as i64])?;
    }
    Ok(())
}

/// Apply a single edit or initialize the dock from an old browser. The
/// caller resolves visibility in this transaction. Only the first write
/// needs the project tree; later edits touch one project and its pin.
pub fn update_dock_pins(
    conn: &Connection,
    user_id: i64,
    visible: &Visible,
    change: &DockPinChange,
) -> Result<Vec<i64>, LificError> {
    savepoint(conn, "update_dock_pins", || {
        let has_dock = conn
            .prepare_cached("SELECT 1 FROM user_docks WHERE user_id = ?1")?
            .exists(params![user_id])?;
        match change {
            DockPinChange::Set { project_id, pinned } => {
                let id = *project_id;
                if visible
                    .as_ref()
                    .is_some_and(|allowed| !allowed.contains(&id))
                    || !conn
                        .prepare_cached("SELECT 1 FROM projects WHERE id = ?1")?
                        .exists([id])?
                {
                    return Err(LificError::NotFound(format!("project {id} not found")));
                }
                if !has_dock {
                    let tree = Tree::load(conn, user_id, visible)?;
                    create(conn, user_id, first_use(&tree))?;
                }
                if *pinned {
                    // Ahead of every stored pin, hidden ones included.
                    conn.execute(
                        "INSERT INTO user_dock_pins (user_id, project_id, sort_order)
                         SELECT ?1, ?2, COALESCE(MIN(sort_order), 0) - 1
                         FROM user_dock_pins WHERE user_id = ?1
                         ON CONFLICT (user_id, project_id) DO NOTHING",
                        params![user_id, id],
                    )?;
                } else {
                    conn.execute(
                        "DELETE FROM user_dock_pins WHERE user_id = ?1 AND project_id = ?2",
                        params![user_id, id],
                    )?;
                }
            }
            DockPinChange::Import { import_ids } => {
                if !has_dock {
                    // Accept each visible project at most once, in browser order.
                    let mut available = Tree::load(conn, user_id, visible)?.projects;
                    let pins = import_ids.iter().copied().filter(|id| available.remove(id));
                    create(conn, user_id, pins)?;
                }
            }
        }
        Ok(visible_pins(conn, user_id, visible)?.unwrap_or_default())
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{seed_project, seed_user};
    use super::super::{create_group, delete_group, layout, move_item};
    use super::*;
    use crate::db::models::{CreateProjectGroup, MoveSidebarItem};
    use crate::db::{self, queries};
    use std::collections::HashSet;

    const ALL: Visible = None;

    /// Projects in the given order, which is also every user's default order.
    fn seed_projects<const N: usize>(conn: &Connection, idents: [&str; N]) -> [i64; N] {
        idents.map(|ident| seed_project(conn, ident))
    }

    fn set(
        conn: &Connection,
        user: i64,
        visible: &Visible,
        project_id: i64,
        pinned: bool,
    ) -> Result<Vec<i64>, LificError> {
        update_dock_pins(
            conn,
            user,
            visible,
            &DockPinChange::Set { project_id, pinned },
        )
    }

    fn pin(conn: &Connection, user: i64, project_id: i64) -> Vec<i64> {
        set(conn, user, &ALL, project_id, true).unwrap()
    }

    fn unpin(conn: &Connection, user: i64, project_id: i64) -> Vec<i64> {
        set(conn, user, &ALL, project_id, false).unwrap()
    }

    fn import(conn: &Connection, user: i64, visible: &Visible, ids: &[i64]) -> Vec<i64> {
        let import_ids = ids.to_vec();
        update_dock_pins(conn, user, visible, &DockPinChange::Import { import_ids }).unwrap()
    }

    /// The dock as the sidebar layout reports it.
    fn shown(conn: &Connection, user: i64, visible: &Visible) -> Option<Vec<i64>> {
        layout(conn, user, visible).unwrap().dock_pins
    }

    #[test]
    fn the_first_edit_starts_from_the_first_four_projects_the_sidebar_shows() {
        let pool = db::open_memory().unwrap();
        let conn = pool.write().unwrap();
        let alice = seed_user(&conn, "alice");
        let bob = seed_user(&conn, "bob");
        let carol = seed_user(&conn, "carol");
        let [p1, p2, p3, p4, p5, p6] = seed_projects(&conn, ["PA", "PB", "PC", "PD", "PE", "PF"]);
        // Alice keeps PE in a folder at the top and can't see PB.
        create_group(
            &conn,
            alice,
            &ALL,
            &CreateProjectGroup {
                name: "Work".into(),
                parent_id: None,
                contains: Some(SidebarItem::Project { id: p5 }),
            },
        )
        .unwrap();
        let visible = Some(HashSet::from([p1, p3, p4, p5, p6]));
        assert_eq!(shown(&conn, alice, &visible), None);
        assert_eq!(
            set(&conn, alice, &visible, p6, true).unwrap(),
            [p6, p5, p1, p3, p4]
        );
        assert_eq!(shown(&conn, alice, &ALL), Some(vec![p6, p5, p1, p3, p4]));

        // Bob's dock is his own, and his first edit may be an unpin.
        assert_eq!(shown(&conn, bob, &ALL), None);
        assert_eq!(unpin(&conn, bob, p1), [p2, p3, p4]);
        // With fewer than four projects the default holds them all, and
        // pinning one of them keeps the order.
        let two = Some(HashSet::from([p3, p6]));
        assert_eq!(set(&conn, carol, &two, p6, true).unwrap(), [p3, p6]);
    }

    #[test]
    fn each_edit_applies_once_to_the_saved_dock_whatever_the_tab_last_saw() {
        let pool = db::open_memory().unwrap();
        let conn = pool.write().unwrap();
        let alice = seed_user(&conn, "alice");
        let [a, b, c, d, e] = seed_projects(&conn, ["A", "B", "C", "D", "E"]);
        assert_eq!(pin(&conn, alice, e), [e, a, b, c, d]);
        // A repeat changes nothing, and pinning a pinned project keeps its place.
        assert_eq!(pin(&conn, alice, e), [e, a, b, c, d]);
        assert_eq!(pin(&conn, alice, c), [e, a, b, c, d]);
        assert_eq!(unpin(&conn, alice, b), [e, a, c, d]);
        assert_eq!(unpin(&conn, alice, b), [e, a, c, d]);
        // Two tabs both showing [e, a, c, d]: one unpins d, then the other
        // pins b. The second edit keeps the first.
        assert_eq!(unpin(&conn, alice, d), [e, a, c]);
        assert_eq!(pin(&conn, alice, b), [b, e, a, c]);
        // Unpinning everything saves an empty dock instead of the default.
        for id in [b, e, a, c] {
            unpin(&conn, alice, id);
        }
        assert_eq!(shown(&conn, alice, &ALL), Some(vec![]));
        assert_eq!(pin(&conn, alice, d), [d]);
    }

    #[test]
    fn pinning_a_hidden_or_missing_project_is_not_found_and_saves_nothing() {
        let pool = db::open_memory().unwrap();
        let conn = pool.write().unwrap();
        let alice = seed_user(&conn, "alice");
        let [a, b] = seed_projects(&conn, ["A", "B"]);
        let only_a = Some(HashSet::from([a]));
        for (visible, project) in [(&only_a, b), (&ALL, 99_999)] {
            for pinned in [true, false] {
                let err = set(&conn, alice, visible, project, pinned).unwrap_err();
                assert!(matches!(err, LificError::NotFound(_)), "got {err:?}");
            }
        }
        // Not even the default shortcuts were saved.
        assert_eq!(shown(&conn, alice, &ALL), None);
        // Once saved, a pin the caller can't see can't be removed either.
        assert_eq!(pin(&conn, alice, a), [a, b]);
        let err = set(&conn, alice, &only_a, b, false).unwrap_err();
        assert!(matches!(err, LificError::NotFound(_)), "got {err:?}");
        assert_eq!(shown(&conn, alice, &ALL), Some(vec![a, b]));
    }

    #[test]
    fn import_fills_an_unsaved_dock_once_and_never_replaces_a_saved_one() {
        let pool = db::open_memory().unwrap();
        let conn = pool.write().unwrap();
        let alice = seed_user(&conn, "alice");
        let dana = seed_user(&conn, "dana");
        let carol = seed_user(&conn, "carol");
        let [a, b, c, d] = seed_projects(&conn, ["A", "B", "C", "D"]);
        let without_d = Some(HashSet::from([a, b, c]));
        // Repeats, a missing id and a hidden project are dropped, in order.
        assert_eq!(
            import(&conn, alice, &without_d, &[c, 99_999, a, c, d, b, a]),
            [c, a, b]
        );
        assert_eq!(shown(&conn, alice, &ALL), Some(vec![c, a, b]));
        // Another browser's copy never replaces the saved dock, edited or not.
        assert_eq!(import(&conn, alice, &without_d, &[b]), [c, a, b]);
        unpin(&conn, alice, a);
        assert_eq!(import(&conn, alice, &ALL, &[d, a]), [c, b]);
        // An admin's visibility (`None`) still drops a missing id.
        assert_eq!(import(&conn, dana, &ALL, &[99_999, d]), [d]);
        // An empty browser dock stays empty rather than becoming the default.
        assert!(import(&conn, carol, &ALL, &[]).is_empty());
        assert_eq!(shown(&conn, carol, &ALL), Some(vec![]));
    }

    #[test]
    fn a_pin_outlives_lost_access_and_folder_changes_but_not_its_project() {
        let pool = db::open_memory().unwrap();
        let conn = pool.write().unwrap();
        let alice = seed_user(&conn, "alice");
        let [a, b, c] = seed_projects(&conn, ["A", "B", "C"]);
        import(&conn, alice, &ALL, &[b, a]);
        // Losing access to A hides its pin without dropping it, so an edit
        // made meanwhile leaves A in its place.
        let without_a = Some(HashSet::from([b, c]));
        assert_eq!(shown(&conn, alice, &without_a), Some(vec![b]));
        assert_eq!(set(&conn, alice, &without_a, c, true).unwrap(), [c, b]);
        assert_eq!(shown(&conn, alice, &ALL), Some(vec![c, b, a]));
        assert_eq!(shown(&conn, alice, &Some(HashSet::new())), Some(vec![]));

        // Filing a project in a folder, or deleting the folder, leaves the
        // dock alone, and the move answers with it.
        let work = create_group(
            &conn,
            alice,
            &ALL,
            &CreateProjectGroup {
                name: "Work".into(),
                parent_id: None,
                contains: None,
            },
        )
        .unwrap()
        .id;
        let moved = move_item(
            &conn,
            alice,
            &ALL,
            &MoveSidebarItem {
                item: SidebarItem::Project { id: b },
                parent_id: Some(work),
                before: None,
            },
        )
        .unwrap();
        assert_eq!(moved.dock_pins, Some(vec![c, b, a]));
        delete_group(&conn, work, alice, &ALL).unwrap();
        assert_eq!(shown(&conn, alice, &ALL), Some(vec![c, b, a]));

        // Deleting a project drops its pin, and the dock stays saved when
        // none are left.
        queries::delete_project(&conn, a).unwrap();
        assert_eq!(shown(&conn, alice, &ALL), Some(vec![c, b]));
        for id in [b, c] {
            queries::delete_project(&conn, id).unwrap();
        }
        assert_eq!(shown(&conn, alice, &ALL), Some(vec![]));
    }

    #[test]
    fn a_failed_edit_leaves_the_dock_as_it_was() {
        let pool = db::open_memory().unwrap();
        let conn = pool.write().unwrap();
        let alice = seed_user(&conn, "alice");
        let [a, b, c, d, e] = seed_projects(&conn, ["A", "B", "C", "D", "E"]);
        // Fail only the insert that pins E.
        conn.execute_batch(&format!(
            "CREATE TRIGGER reject_pin BEFORE INSERT ON user_dock_pins
             WHEN NEW.project_id = {e} BEGIN SELECT RAISE(ABORT, 'test failure'); END;"
        ))
        .unwrap();
        // The first edit's default shortcuts are rolled back with it.
        assert!(set(&conn, alice, &ALL, e, true).is_err());
        assert_eq!(shown(&conn, alice, &ALL), None);
        assert_eq!(unpin(&conn, alice, a), [b, c, d]);
        assert!(set(&conn, alice, &ALL, e, true).is_err());
        assert_eq!(shown(&conn, alice, &ALL), Some(vec![b, c, d]));
    }
}
