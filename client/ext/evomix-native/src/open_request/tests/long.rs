//! Texts that are too long to show at once.

use super::*;

/// Every text of a request, wherever it stands.
fn texts(opened: OpenRequest) -> Vec<Exact> {
    let offers = opened.offers.into_iter();
    let offered = offers.flat_map(|offer| offer.texts.into_iter().chain(offer.commands));
    let fields = opened.input.into_iter().chain(opened.details);
    let files = opened.files.into_iter().flat_map(|file| {
        let places = [Some(file.path), file.to, file.leads_to, file.to_leads_to];
        places.into_iter().flatten().chain([file.difference])
    });
    [
        opened.subagent,
        opened.reason,
        opened.text,
        opened.folder,
        opened.shell,
        opened.target,
        opened.address.map(|address| address.end),
        opened.protocol,
        opened.server,
        opened.tool,
        opened.about,
    ]
    .into_iter()
    .chain(opened.rights.into_iter().map(|right| right.name))
    .flatten()
    .chain(fields.flat_map(|field| [field.name, field.value]))
    .chain(files)
    .chain(offered)
    .collect()
}

/// Everything that an agent can say, as often as it can say it, and how many texts that are.
fn long_requests(long: &str) -> [(Request, usize); 8] {
    let text = || long.to_owned();
    let field = || protocol::Detail {
        name: text(),
        value: text(),
    };
    let asked = Request {
        subagent: Some(text()),
        reason: Some(text()),
        about: About::Approval(Approval {
            action: npm_test(Vec::new()),
            details: vec![field()],
            grants: vec![
                Grant::SameCommand {
                    folder: Some(text()),
                },
                Grant::Rules(vec![text()]),
                Grant::FileChanges {
                    folders: vec![text()],
                    commands: vec![text()],
                },
                Grant::Folders(vec![text()]),
            ],
            only_subagent: false,
        }),
        ..request(npm_test(Vec::new()))
    };
    let command = Action::Command {
        command: text(),
        folder: text(),
        shell: Some(text()),
        rights: vec![protocol::Right::Read(Place::Path(text()))],
    };
    let input = Action::Input {
        text: text(),
        program: text(),
    };
    let target = EditKind::Move {
        to: text(),
        leads_to: Some(text()),
    };
    let moved = FileEdit {
        leads_to: Some(text()),
        ..edit(long, target, long)
    };
    let address = format!("https://example.com/{long}");
    let tool = Action::Tool {
        server: Some(text()),
        name: text(),
        about: Some(text()),
        input: vec![field()],
    };
    let plan = Action::Plan {
        text: text(),
        file: Some(text()),
    };
    [
        (asked, 9),
        (request(command), 4),
        (request(input), 2),
        (request(Action::Files(vec![moved])), 5),
        (request(Action::Read(text())), 1),
        (request(Action::Fetch { address }), 1),
        (request(tool), 5),
        (request(plan), 2),
    ]
}

#[test]
fn a_text_that_is_too_long_has_a_gap_wherever_it_stands() {
    for (asked, count) in long_requests(&"a".repeat(66_000)) {
        let cut = texts(open(asked.clone()));
        let missing = cut.iter().filter(|text| text.missing > 0.0);
        assert_eq!(missing.count(), count, "{:?}", asked.about);

        let whole = OpenRequest::read(asked, true).map(texts);
        let whole = whole.unwrap_or_default();
        assert_eq!(whole.len(), cut.len());
        assert!(whole.iter().all(|text| text.missing == 0.0));
    }
}
