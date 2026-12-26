// Only v0.1.63 and newer understand screenshot metadata.
#[test]
fn installed_gallery_includes_localized_captions() {
    let f = Fixture::new(false);
    let shots = f.host.installed_screenshots(ID).unwrap();
    assert_eq!(shots.len(), 3);
    assert!(shots[0].alt.contains(".env"));
    for shot in shots {
        assert_eq!(shot.mime, "image/png");
        assert!(shot.data.starts_with("iVBORw0KGgo"));
        assert!(!shot.alt.is_empty());
        assert!(shot.alt_locales["zh"].contains("检查") || shot.alt_locales["zh"].contains("提交"));
    }
}
