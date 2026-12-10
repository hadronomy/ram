//! Sessions with the real server, as an editor drives it.

mod support;
mod workspace;

use lsp_server::ErrorCode;
use lsp_types as lsp;

use crate::support::{TestServer, document, edit, whole};

#[test]
fn utf8_wins_when_the_client_offers_it() {
    let server = TestServer::with_encodings(Some(&["utf-16", "utf-8"]));
    assert_eq!(server.capabilities.position_encoding, Some(lsp::PositionEncodingKind::UTF8));
    let server = TestServer::new();
    assert_eq!(server.capabilities.position_encoding, Some(lsp::PositionEncodingKind::UTF16));
}

#[test]
fn diagnostics_follow_the_document_and_carry_its_version() {
    let server = TestServer::new();
    let uri = server.open("a.ram", "STORE =1\nHALT\n");
    assert_eq!(
        server.diagnostics(&uri),
        (Some(1), vec!["0:0: STORE does not take immediate operands".to_owned()])
    );

    server.change(&uri, 2, vec![whole("READ 1\nWRITE 1\nHALT\n")]);
    assert_eq!(server.diagnostics(&uri), (Some(2), vec![]));

    server.notify::<lsp::DidCloseTextDocumentNotification>(lsp::DidCloseTextDocumentParams {
        text_document: document(&uri),
    });
    assert_eq!(server.diagnostics(&uri), (None, vec![]));
}

/// `𝄞` is 4 bytes, 2 UTF-16 units and 1 character, so the same place has a
/// different column in each encoding. The new line names the instruction the
/// edit made, so a wrong conversion shows up as a different name.
#[test]
fn edits_after_non_ascii_text_land_where_the_client_means() {
    for (encodings, column) in [(None, 10), (Some(&["utf-8"][..]), 12)] {
        let server = TestServer::with_encodings(encodings);
        let uri = server.open("a.ram", "HALT # 𝄞 ab\n");
        assert_eq!(server.diagnostics(&uri), (Some(1), vec![]));
        // Replace the `a` with `a`, a line break and `FROB`.
        server.change(&uri, 2, vec![edit((0, column), (0, column + 1), "a\nFROB")]);
        let (_, diagnostics) = server.diagnostics(&uri);
        assert_eq!(
            diagnostics,
            ["1:0: unknown instruction `FROBB`", "1:0: unreachable code"],
            "{encodings:?}"
        );
    }
}

#[test]
fn a_column_past_the_end_of_a_line_means_its_end() {
    let server = TestServer::new();
    let uri = server.open("a.ram", "HALT\nHALT\n");
    let _ = server.diagnostics(&uri);
    server.change(&uri, 2, vec![edit((0, 99), (0, 99), " 1")]);
    let (_, diagnostics) = server.diagnostics(&uri);
    assert_eq!(diagnostics, ["0:0: HALT takes no operand"]);
}

#[test]
fn semantic_tokens_cover_the_document_or_a_range() {
    let server = TestServer::new();
    let uri = server.open("a.ram", "loop: LOAD =5\n  JUMP loop\n");
    let tokens = |result: Option<lsp::SemanticTokens>| -> Vec<[u32; 4]> {
        result
            .unwrap()
            .data
            .iter()
            .map(|t| [t.delta_line, t.delta_start, t.length, t.token_type])
            .collect()
    };
    let full = server.request::<lsp::SemanticTokensRequest>(lsp::SemanticTokensParams {
        text_document: document(&uri),
        work_done_progress_params: lsp::WorkDoneProgressParams::default(),
        partial_result_params: lsp::PartialResultParams::default(),
    });
    // Label, `:`, LOAD, `=`, 5; then JUMP and the label on the next line.
    assert_eq!(
        tokens(full),
        [
            [0, 0, 4, 1],
            [0, 4, 1, 4],
            [0, 2, 4, 0],
            [0, 5, 1, 4],
            [0, 1, 1, 3],
            [1, 2, 4, 0],
            [0, 5, 4, 1]
        ]
    );
    let second_line =
        server.request::<lsp::SemanticTokensRangeRequest>(lsp::SemanticTokensRangeParams {
            text_document: document(&uri),
            range: lsp::Range {
                start: lsp::Position { line: 1, character: 0 },
                end: lsp::Position { line: 1, character: 11 },
            },
            work_done_progress_params: lsp::WorkDoneProgressParams::default(),
            partial_result_params: lsp::PartialResultParams::default(),
        });
    assert_eq!(tokens(second_line), [[1, 2, 4, 0], [0, 5, 4, 1]]);
}

#[test]
fn completion_offers_every_instruction() {
    let server = TestServer::new();
    let uri = server.open("a.ram", "\n");
    let items = server.request::<lsp::CompletionRequest>(lsp::CompletionParams {
        context: None,
        work_done_progress_params: lsp::WorkDoneProgressParams::default(),
        partial_result_params: lsp::PartialResultParams::default(),
        text_document_position_params: lsp::TextDocumentPositionParams {
            text_document: document(&uri),
            position: lsp::Position { line: 0, character: 0 },
        },
    });
    let Some(lsp::CompletionResponse::CompletionItemList(items)) = items else { panic!("a list") };
    let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "LOAD", "STORE", "ADD", "SUB", "MUL", "DIV", "JUMP", "JGTZ", "JZERO", "READ", "WRITE",
            "HALT"
        ]
    );
}

fn big() -> String {
    "loop: LOAD 1\n  ADD =1\n  STORE 1\n  JGTZ loop\n".repeat(25_000)
}

fn tokens_params(uri: &lsp::Uri) -> lsp::SemanticTokensParams {
    lsp::SemanticTokensParams {
        text_document: document(uri),
        work_done_progress_params: lsp::WorkDoneProgressParams::default(),
        partial_result_params: lsp::PartialResultParams::default(),
    }
}

/// The request takes its snapshot before the edit, and the edit cancels it.
#[test]
fn an_edit_cancels_a_request_that_is_still_running() {
    let server = TestServer::new();
    let uri = server.open("big.ram", &big());
    let id = server.send::<lsp::SemanticTokensRequest>(tokens_params(&uri));
    server.change(&uri, 2, vec![whole("HALT\n")]);
    let response = server.response(&id);
    assert_eq!(response.response_result.unwrap_err().code, ErrorCode::ContentModified as i32);
    // The next request sees the edit.
    let tokens = server.request::<lsp::SemanticTokensRequest>(tokens_params(&uri)).unwrap();
    assert_eq!(tokens.data.len(), 1);
}

#[test]
fn a_cancelled_request_gets_exactly_one_answer() {
    let server = TestServer::new();
    let uri = server.open("big.ram", &big());
    let cancelled = server.send::<lsp::SemanticTokensRequest>(tokens_params(&uri));
    let id = match cancelled.to_string().parse::<i32>() {
        Ok(id) => lsp::Id::Int(id),
        Err(_) => lsp::Id::String(cancelled.to_string()),
    };
    server.notify::<lsp::CancelNotification>(lsp::CancelParams { id });
    let after = server.send::<lsp::SemanticTokensRequest>(tokens_params(&uri));

    let first = server.next_response();
    assert_eq!(first.id, cancelled);
    assert_eq!(first.response_result.unwrap_err().code, ErrorCode::RequestCanceled as i32);
    // The worker's own answer for the cancelled request is dropped, so the
    // next response is the request after it.
    assert_eq!(server.next_response().id, after);
}

/// The server has at most 4 workers, so checks of 4 large documents keep
/// busy every worker that takes them.
#[test]
fn a_request_answers_while_checks_fill_the_workers() {
    let server = TestServer::new();
    let large: Vec<_> = (0..4).map(|i| server.open(&format!("large{i}.ram"), &big())).collect();
    let small = server.open("small.ram", "start: HALT\n");
    let id = server.send::<lsp::DocumentSymbolRequest>(lsp::DocumentSymbolParams {
        text_document: document(&small),
        work_done_progress_params: lsp::WorkDoneProgressParams::default(),
        partial_result_params: lsp::PartialResultParams::default(),
    });
    assert!(server.response(&id).response_result.is_ok());
    let checked = server.unread_diagnostics();
    assert!(large.iter().all(|uri| !checked.contains(uri)), "checked first: {checked:?}");
}

#[test]
fn an_unknown_request_is_refused() {
    let server = TestServer::new();
    let id = server.send::<lsp::WorkspaceSymbolRequest>(lsp::WorkspaceSymbolParams {
        query: String::new(),
        work_done_progress_params: lsp::WorkDoneProgressParams::default(),
        partial_result_params: lsp::PartialResultParams::default(),
    });
    let error = server.response(&id).response_result.unwrap_err();
    assert_eq!(error.code, ErrorCode::MethodNotFound as i32);
}

#[test]
fn a_request_for_a_closed_document_is_invalid() {
    let server = TestServer::new();
    let id = server
        .send::<lsp::SemanticTokensRequest>(tokens_params(&lsp::Uri("file:///nowhere.ram".into())));
    let error = server.response(&id).response_result.unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidParams as i32);
    assert_eq!(error.message, "file:///nowhere.ram is not open");
}

fn at(uri: &lsp::Uri, line: u32, character: u32) -> lsp::TextDocumentPositionParams {
    lsp::TextDocumentPositionParams {
        text_document: document(uri),
        position: lsp::Position { line, character },
    }
}

fn spans(locations: impl IntoIterator<Item = lsp::Range>) -> Vec<String> {
    locations
        .into_iter()
        .map(|range| {
            format!(
                "{}:{}-{}:{}",
                range.start.line, range.start.character, range.end.line, range.end.character
            )
        })
        .collect()
}

#[test]
fn labels_go_to_their_definition_and_list_their_uses() {
    let server = TestServer::new();
    // The comment's `é` takes 2 bytes and 1 UTF-16 unit, so columns show the
    // conversion.
    let uri = server.open("a.ram", "# é\nloop: LOAD 1\n  JGTZ loop\n  JUMP loop\n");
    let definition = server.request::<lsp::DefinitionRequest>(lsp::DefinitionParams {
        text_document_position_params: at(&uri, 3, 8),
        work_done_progress_params: lsp::WorkDoneProgressParams::default(),
        partial_result_params: lsp::PartialResultParams::default(),
    });
    let Some(lsp::DefinitionResponse::Definition(lsp::Definition::Location(location))) = definition
    else {
        panic!("one location, got {definition:?}");
    };
    assert_eq!(spans([location.range]), ["1:0-1:4"]);

    let references = |include_declaration| {
        let locations = server.request::<lsp::ReferencesRequest>(lsp::ReferenceParams {
            context: lsp::ReferenceContext { include_declaration },
            text_document_position_params: at(&uri, 1, 2),
            work_done_progress_params: lsp::WorkDoneProgressParams::default(),
            partial_result_params: lsp::PartialResultParams::default(),
        });
        spans(locations.unwrap().into_iter().map(|location| location.range))
    };
    assert_eq!(references(true), ["1:0-1:4", "2:7-2:11", "3:7-3:11"]);
    assert_eq!(references(false), ["2:7-2:11", "3:7-3:11"]);

    let highlights =
        server.request::<lsp::DocumentHighlightRequest>(lsp::DocumentHighlightParams {
            text_document_position_params: at(&uri, 2, 9),
            work_done_progress_params: lsp::WorkDoneProgressParams::default(),
            partial_result_params: lsp::PartialResultParams::default(),
        });
    let kinds: Vec<_> = highlights.unwrap().into_iter().map(|it| it.kind.unwrap()).collect();
    assert_eq!(
        kinds,
        [
            lsp::DocumentHighlightKind::Write,
            lsp::DocumentHighlightKind::Read,
            lsp::DocumentHighlightKind::Read
        ]
    );
}

#[test]
fn renaming_a_label_edits_every_place_that_names_it() {
    let server = TestServer::new();
    let uri = server.open("a.ram", "loop: LOAD 1\n  JGTZ loop\nend: HALT\n");
    let prepared = server.request::<lsp::PrepareRenameRequest>(lsp::PrepareRenameParams {
        text_document_position_params: at(&uri, 1, 8),
        work_done_progress_params: lsp::WorkDoneProgressParams::default(),
    });
    let Some(lsp::PrepareRenameResult::Range(range)) = prepared else {
        panic!("a range, got {prepared:?}")
    };
    assert_eq!(spans([range]), ["1:7-1:11"]);

    let rename = |new_name: &str| {
        let id = server.send::<lsp::RenameRequest>(lsp::RenameParams {
            new_name: new_name.to_owned(),
            text_document_position_params: at(&uri, 0, 1),
            work_done_progress_params: lsp::WorkDoneProgressParams::default(),
        });
        server.response(&id).response_result
    };
    let edit: Option<lsp::WorkspaceEdit> =
        serde_json::from_value(rename("again").unwrap()).unwrap();
    let edits = &edit.unwrap().changes.unwrap()[&uri];
    assert_eq!(spans(edits.iter().map(|edit| edit.range)), ["0:0-0:4", "1:7-1:11"]);
    assert!(edits.iter().all(|edit| edit.new_text == "again"));

    let refused = rename("end").unwrap_err();
    assert_eq!(refused.code, ErrorCode::RequestFailed as i32);
    assert_eq!(refused.message, "`end` already names something in this module");
}

#[test]
fn the_outline_lists_labels_and_a_jump_completes_to_them() {
    let server = TestServer::new();
    let uri = server.open("a.ram", "start: READ 1\nloop: JGTZ \nend: HALT\n");
    let symbols = server.request::<lsp::DocumentSymbolRequest>(lsp::DocumentSymbolParams {
        text_document: document(&uri),
        work_done_progress_params: lsp::WorkDoneProgressParams::default(),
        partial_result_params: lsp::PartialResultParams::default(),
    });
    let Some(lsp::DocumentSymbolResponse::DocumentSymbolList(symbols)) = symbols else {
        panic!("a list")
    };
    let names: Vec<(&str, String)> = symbols
        .iter()
        .map(|it| (it.name.as_str(), spans([it.selection_range]).remove(0)))
        .collect();
    assert_eq!(
        names,
        [
            ("start", "0:0-0:5".to_owned()),
            ("loop", "1:0-1:4".to_owned()),
            ("end", "2:0-2:3".to_owned())
        ]
    );

    let items = server.request::<lsp::CompletionRequest>(lsp::CompletionParams {
        context: None,
        work_done_progress_params: lsp::WorkDoneProgressParams::default(),
        partial_result_params: lsp::PartialResultParams::default(),
        text_document_position_params: at(&uri, 1, 11),
    });
    let Some(lsp::CompletionResponse::CompletionItemList(items)) = items else { panic!("a list") };
    let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
    assert_eq!(labels, ["start", "loop", "end"]);
}

#[test]
fn hover_shows_what_an_instruction_does_and_what_it_reads() {
    let server = TestServer::new();
    let uri = server.open("a.ram", "LOAD =4\nSTORE 2\nADD 2\nHALT\n");
    let hover = server.request::<lsp::HoverRequest>(lsp::HoverParams {
        text_document_position_params: at(&uri, 2, 1),
        work_done_progress_params: lsp::WorkDoneProgressParams::default(),
    });
    let hover = hover.expect("a hover");
    let lsp::Contents::MarkupContent(markup) = hover.contents else { panic!("Markdown") };
    assert_eq!(markup.kind, lsp::MarkupKind::Markdown);
    assert_eq!(
        markup.value,
        "**ADD**: Add the operand's value to the accumulator.\n\nBefore it runs, the accumulator is `4`, `R2` is `4`."
    );
    assert_eq!(spans([hover.range.unwrap()]), ["2:0-2:5"]);
}

#[test]
fn the_control_flow_graph_comes_as_mermaid() {
    let server = TestServer::new();
    let uri = server.open("a.ram", "LOAD =0\nJZERO done\nWRITE =1\ndone: HALT\n");
    let graph = server.request::<ram_lsp::ext::ControlFlowGraph>(document(&uri));
    assert_eq!(
        graph,
        "flowchart TD\n    b0[\"LOAD =0<br/>JZERO done\"]\n    b1[\"WRITE =1\"]:::unreachable\n    b2[\"HALT\"]\n    \
         b0 -- taken --> b2\n    b0 -. otherwise .-> b1\n    b1 -.-> b2\n    classDef unreachable stroke-dasharray: 4 3\n"
    );
}
