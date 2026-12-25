use shark::Config;
use std::path::PathBuf;

#[test]
fn test_default_config() {
    let config = Config::default();
    assert_eq!(config.view_mode, "grid");
    assert!(!config.show_hidden);
    assert_eq!(config.sort_by, "name");
    assert!(!config.sort_reversed);
    assert_eq!(config.background_mode, "frosted");
    assert!(config.window_width >= 800);
    assert!(config.window_height >= 600);
}

#[test]
fn test_config_bookmarks() {
    // Bookmark helpers persist changes, so run this test with its own config directory.
    if std::env::var_os("SHARK_BOOKMARK_TEST_CHILD").is_none() {
        let config_home = tempfile::tempdir().unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "test_config_bookmarks"])
            .env("XDG_CONFIG_HOME", config_home.path())
            .env("SHARK_BOOKMARK_TEST_CHILD", "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let mut config = Config::default();
    let sample = PathBuf::from("/tmp/my_favorite_folder");

    config.add_bookmark(&sample);
    assert!(config.bookmarks.contains(&sample));

    // Adding duplicate does not add twice
    config.add_bookmark(&sample);
    assert_eq!(config.bookmarks.iter().filter(|&p| p == &sample).count(), 1);

    config.remove_bookmark(&sample);
    assert!(!config.bookmarks.contains(&sample));
}

#[test]
fn tags_round_trip_and_toggle_independently_of_filename() {
    let mut config = Config::default();
    let path = std::path::Path::new("/tmp/report.txt");
    config.toggle_tag(path, "Important");
    config.toggle_tag(path, "Work");

    let json = serde_json::to_value(&config).unwrap();
    let mut restored: Config = serde_json::from_value(json.clone()).unwrap();
    restored.toggle_tag(path, "Important");
    assert_eq!(restored.tags.get(path).unwrap(), &["Work"]);
    restored.toggle_tag(path, "Work");
    assert!(restored.tags.is_empty());

    let mut old = json;
    old.as_object_mut().unwrap().remove("tags");
    assert!(
        serde_json::from_value::<Config>(old)
            .unwrap()
            .tags
            .is_empty()
    );
}

#[test]
fn filters_round_trip_and_default_for_existing_configs() {
    use shark::config::{DateFilter, SizeFilter, TypeFilter};

    let config = Config {
        type_filter: TypeFilter::Images,
        date_filter: DateFilter::Last7Days,
        size_filter: SizeFilter::Medium,
        sort_folders_first: false,
        ..Config::default()
    };
    let mut json = serde_json::to_value(config).unwrap();
    let restored: Config = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(restored.type_filter, TypeFilter::Images);
    assert_eq!(restored.date_filter, DateFilter::Last7Days);
    assert_eq!(restored.size_filter, SizeFilter::Medium);
    assert!(!restored.sort_folders_first);

    for field in [
        "type_filter",
        "date_filter",
        "size_filter",
        "sort_folders_first",
    ] {
        json.as_object_mut().unwrap().remove(field);
    }
    let old: Config = serde_json::from_value(json).unwrap();
    assert_eq!(old.type_filter, TypeFilter::All);
    assert_eq!(old.date_filter, DateFilter::Any);
    assert_eq!(old.size_filter, SizeFilter::Any);
    assert!(old.sort_folders_first);
}

#[test]
fn zoom_round_trips_and_defaults_for_older_config() {
    let config = Config {
        zoom: 180.,
        ..Config::default()
    };
    let mut json = serde_json::to_value(config).unwrap();
    assert_eq!(
        serde_json::from_value::<Config>(json.clone()).unwrap().zoom,
        180.
    );
    json.as_object_mut().unwrap().remove("zoom");
    assert_eq!(
        serde_json::from_value::<Config>(json).unwrap().zoom,
        Config::default().zoom
    );
}

#[test]
fn session_and_saved_searches_round_trip_and_load_old_config() {
    use shark::config::{SavedSearch, SessionTab};
    let mut config = Config::default();
    config.session_tabs = vec![SessionTab {
        path: PathBuf::from("/tmp"),
        scroll_y: -240.,
    }];
    config.active_tab = 0;
    config.split_path = Some(PathBuf::from("/"));
    config.active_on_right = true;
    config.saved_searches = vec![SavedSearch {
        root: PathBuf::from("/tmp"),
        query: "ext:png min:1KB".into(),
    }];
    let mut json = serde_json::to_value(&config).unwrap();
    let restored: Config = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(restored.session_tabs[0].scroll_y, -240.);
    assert!(restored.active_on_right);
    assert_eq!(restored.saved_searches[0].query, "ext:png min:1KB");
    for field in [
        "session_tabs",
        "active_tab",
        "split_path",
        "active_on_right",
        "saved_searches",
    ] {
        json.as_object_mut().unwrap().remove(field);
    }
    let restored: Config = serde_json::from_value(json).unwrap();
    assert!(restored.session_tabs.is_empty());
    assert!(restored.saved_searches.is_empty());
}

#[test]
fn folder_views_and_accessibility_load_old_configs() {
    use shark::config::FolderView;
    let mut config = Config::default();
    config.folder_views.insert(
        PathBuf::from("/tmp/example"),
        FolderView {
            view: "list".into(),
            sort: "size".into(),
            reversed: true,
            folders_first: false,
            zoom: 180.,
        },
    );
    config
        .shortcuts
        .insert("Search".into(), "ctrl-shift-f".into());
    config.reduced_motion = true;
    config.high_contrast = true;
    let mut json = serde_json::to_value(config).unwrap();
    let restored: Config = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(
        restored.folder_views[&PathBuf::from("/tmp/example")].zoom,
        180.
    );
    assert!(restored.high_contrast && restored.reduced_motion);
    assert_eq!(restored.shortcuts["Search"], "ctrl-shift-f");
    for field in [
        "folder_views",
        "shortcuts",
        "reduced_motion",
        "high_contrast",
    ] {
        json.as_object_mut().unwrap().remove(field);
    }
    let restored: Config = serde_json::from_value(json).unwrap();
    assert!(restored.folder_views.is_empty() && restored.shortcuts.is_empty());
    assert!(!restored.reduced_motion && !restored.high_contrast);
}

#[test]
fn enable_thumbnails_round_trips_and_defaults_true_for_older_configs() {
    let config = Config {
        enable_thumbnails: false,
        ..Config::default()
    };
    let mut json = serde_json::to_value(config).unwrap();
    assert!(
        !serde_json::from_value::<Config>(json.clone())
            .unwrap()
            .enable_thumbnails
    );
    json.as_object_mut().unwrap().remove("enable_thumbnails");
    assert!(serde_json::from_value::<Config>(json).unwrap().enable_thumbnails);
}

#[test]
fn tag_defs_round_trip_and_default_for_older_configs() {
    let config = Config::default();
    assert!(!config.tag_defs.iter().any(|t| t.name == "Orange"));
    assert!(config.tag_defs.iter().any(|t| t.name == "Urgent"));
    let mut json = serde_json::to_value(&config).unwrap();
    json.as_object_mut().unwrap().remove("tag_defs");
    let old: Config = serde_json::from_value(json).unwrap();
    assert_eq!(old.tag_defs.len(), config.tag_defs.len());
}
