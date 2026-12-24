//! A file only a Feature's description uses travels with the project archive
//! (migration 083): the bytes, the row that keeps them, and the rewritten
//! reference in the description.

use super::*;
use crate::db::queries::attachments as att;

const BYTES: &[u8] = b"refund flow screenshot";

/// A project whose one Feature keeps one file nothing else links.
fn seed(pool: &DbPool, store: &AttachmentStore) {
    let hash = store.write(BYTES).unwrap();
    let conn = pool.write().unwrap();
    conn.execute_batch(
        "INSERT INTO projects(id,name,identifier) VALUES(10,'Shop','SHOP');
         INSERT INTO features(id,project_id,sequence,title,description)
         VALUES(100,10,1,'Refunds','Partial refunds.

![flow](/api/attachments/81)');",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO attachments(id,sha256,filename,mime,size_bytes,uploader_id)
         VALUES(81,?1,'flow.png','image/png',?2,1)",
        params![hash, BYTES.len() as i64],
    )
    .unwrap();
    conn.execute_batch("INSERT INTO feature_attachments(feature_id,attachment_id) VALUES(100,81);")
        .unwrap();
}

#[test]
fn a_file_only_a_feature_uses_survives_a_round_trip() {
    let (source, dir, store) = tests::fixture();
    seed(&source, &store);
    let archive = dir.path().join("shop.tar.gz");
    export(&source, &store, "SHOP", &archive).unwrap();

    let (dest, _destdir, deststore) = tests::fixture();
    {
        // Occupy the source IDs so every one has to be remapped.
        let c = dest.write().unwrap();
        c.execute_batch(
            "INSERT INTO projects(id,name,identifier) VALUES(10,'Existing','EX');
             INSERT INTO features(id,project_id,sequence,title) VALUES(100,10,1,'Existing');",
        )
        .unwrap();
        let hash = deststore.write(b"existing").unwrap();
        c.execute(
            "INSERT INTO attachments(id,sha256,filename,mime,size_bytes) VALUES(81,?1,'x.txt','text/plain',8)",
            [&hash],
        )
        .unwrap();
        c.execute_batch(
            "INSERT INTO feature_attachments(feature_id,attachment_id) VALUES(100,81);",
        )
        .unwrap();
    }
    import(&dest, &deststore, &archive, "owner").unwrap();

    let c = dest.read().unwrap();
    let (feature, description): (i64, String) = c
        .query_row(
            "SELECT f.id, f.description FROM features f JOIN projects p ON p.id = f.project_id
             WHERE p.identifier = 'SHOP'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let (kept, sha): (i64, String) = c
        .query_row(
            "SELECT a.id, a.sha256 FROM feature_attachments fa
             JOIN attachments a ON a.id = fa.attachment_id
             WHERE fa.feature_id = ?1",
            [feature],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_ne!(kept, 81, "the attachment was remapped");
    assert_eq!(
        description,
        format!("Partial refunds.\n\n![flow](/api/attachments/{kept})"),
        "the description points at the imported file, not an unresolved one"
    );
    assert_eq!(deststore.read(&sha).unwrap(), BYTES);
    assert!(
        att::find_orphans(&c, -60)
            .unwrap()
            .iter()
            .all(|o| o.id != kept),
        "the imported file is kept, so the sweep leaves it"
    );
}

#[test]
fn an_archive_whose_feature_keeps_a_missing_file_is_refused() {
    let (source, dir, store) = tests::fixture();
    seed(&source, &store);
    let mut m = collect_manifest(&source.read().unwrap(), "SHOP").unwrap();
    let name = m.blobs[0].sha256.clone();
    // Point the keeping row at an attachment the archive does not carry.
    let s = spec("feature_attachments").unwrap();
    let table = m
        .tables
        .iter_mut()
        .find(|t| t.name == "feature_attachments")
        .unwrap();
    assert_eq!(table.rows.len(), 1);
    s.set(&mut table.rows[0], "attachment_id", 999.into());
    let path = dir.path().join("broken.tar.gz");
    tests::write_manifest(&path, &m, &[(&name, BYTES)]);

    let (dest, _destdir, deststore) = tests::fixture();
    assert!(import(&dest, &deststore, &path, "owner").is_err());
    let projects: i64 = dest
        .read()
        .unwrap()
        .query_row("SELECT count(*) FROM projects", [], |r| r.get(0))
        .unwrap();
    assert_eq!(projects, 0);
}
