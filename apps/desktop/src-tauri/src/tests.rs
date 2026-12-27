    use super::*;

    #[test]
    fn test_prepare_extension_files_integrity() {
        let res = prepare_extension_files_internal();
        assert!(res.is_ok(), "prepare_extension_files failed: {:?}", res);
        let path = PathBuf::from(res.unwrap());
        assert!(path.exists(), "Target folder should exist");
        assert!(
            path.join("manifest.json").exists(),
            "manifest.json should exist"
        );
        assert!(
            path.join("hashes.json").exists(),
            "hashes.json should exist"
        );
    }

    #[test]
    fn test_system_downloads_dir() {
        let dir = get_system_downloads_dir_internal();
        assert!(
            !dir.is_empty(),
            "System downloads directory should not be empty"
        );
    }
