use berm_api::{
    digest,
    skill::{MAX_FILES, Skills},
};
use serde_json::json;

fn file(key: &str, text: &str) -> (String, Vec<u8>) {
    (key.to_owned(), text.as_bytes().to_vec())
}

const GUIDE: &str = "---\nname: guide\ndescription: Guide a caller.\nmetadata:\n  version: \"2\"\n  tags: [a, b]\n---\n\n# Guide\n";

#[test]
fn skills_carry_frontmatter_verbatim_and_each_files_bytes() {
    let skills = Skills::new([
        file("guide/SKILL.md", GUIDE),
        file("guide/references/notes.md", "notes"),
        file(
            "other/SKILL.md",
            "---\nname: other\ndescription: Other.\n---\n",
        ),
    ])
    .unwrap();
    let guide = &skills.index[0];
    assert_eq!(guide.name, "guide");
    assert_eq!(
        serde_json::Value::Object(guide.frontmatter.clone()),
        json!({"name": "guide", "description": "Guide a caller.", "metadata": {"version": "2", "tags": ["a", "b"]}})
    );
    let paths: Vec<_> = guide.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["SKILL.md", "references/notes.md"]);
    assert_eq!(guide.files[1].digest, digest::of(b"notes"));
    assert_eq!(guide.files[1].size, 5);
    assert_eq!(
        skills.file("guide", "references/notes.md"),
        Some(&b"notes"[..])
    );
    assert_eq!(skills.file("guide", "SKILL.md"), Some(GUIDE.as_bytes()));
    assert!(
        skills
            .file("other", "SKILL.md")
            .unwrap()
            .starts_with(b"---\nname: other")
    );
    assert_eq!(skills.file("guide", "missing.md"), None);
}

#[test]
fn skills_refuse_what_the_specification_refuses() {
    let many = (0..MAX_FILES).map(|i| file(&format!("guide/{i}.md"), ""));
    for files in [
        vec![file("guide/notes.md", "no SKILL.md")],
        vec![file("guide/SKILL.md", "# no frontmatter")],
        vec![file(
            "guide/SKILL.md",
            "---\nname: other\ndescription: d\n---\n",
        )],
        vec![file("guide/SKILL.md", "---\nname: guide\n---\n")],
        vec![file(
            "Guide/SKILL.md",
            "---\nname: Guide\ndescription: d\n---\n",
        )],
        vec![file(
            "a--b/SKILL.md",
            "---\nname: a--b\ndescription: d\n---\n",
        )],
        vec![file("guide/SKILL.md", "---\nname: guide\ndescription: d\n")],
        many.chain([file("guide/SKILL.md", GUIDE)]).collect(),
        vec![file("SKILL.md", GUIDE)],
    ] {
        assert!(Skills::new(files).is_err());
    }
}
