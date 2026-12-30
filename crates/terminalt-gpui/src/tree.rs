use super::*;
use crate::assets::Change;
use std::collections::HashSet;
use terminalt_core::assets::DEFAULT_GROUP_ID;
use terminalt_core::models::{ConnectionGroup, ConnectionProfile, GroupNameRequest};

#[derive(Clone, Copy)]
pub(super) enum Row<'a> {
    Folder(&'a ConnectionGroup, usize),
    Server(&'a ConnectionProfile, usize),
}
impl Row<'_> {
    pub(super) fn id(self) -> String {
        match self {
            Self::Folder(g, _) => g.id.clone(),
            Self::Server(p, _) => p.id.clone(),
        }
    }
}

pub(super) fn rows<'a>(
    data: &'a ConnectionAssetSnapshot,
    collapsed: &HashSet<String>,
    query: &str,
) -> Vec<Row<'a>> {
    let query = query.trim().to_lowercase();
    let mut result = vec![];
    let mut stack: Vec<_> = data
        .groups
        .iter()
        .rev()
        .filter(|g| g.parent_group_id.is_none())
        .map(|g| (g, 0, false))
        .collect();
    let mut seen = HashSet::new();
    while let Some((g, depth, inherited)) = stack.pop() {
        if !seen.insert(&g.id) {
            continue;
        }
        let show = inherited || g.name.to_lowercase().contains(&query);
        result.push(Row::Folder(g, depth));
        if query.is_empty() && collapsed.contains(&g.id) {
            continue;
        }
        for p in data.connections.iter().filter(|p| p.group_id == g.id) {
            if show
                || [&p.name, &p.host, &p.username]
                    .into_iter()
                    .chain(&p.tags)
                    .any(|v| v.to_lowercase().contains(&query))
            {
                result.push(Row::Server(p, depth + 1));
            }
        }
        stack.extend(
            data.groups
                .iter()
                .rev()
                .filter(|c| c.parent_group_id.as_ref() == Some(&g.id))
                .map(|c| (c, depth + 1, show)),
        );
    }
    if !query.is_empty() {
        let mut keep = HashSet::new();
        let mut ancestors = vec![];
        for row in &result {
            match row {
                Row::Folder(g, d) => {
                    ancestors.truncate(*d);
                    ancestors.push(&g.id);
                    if g.name.to_lowercase().contains(&query) {
                        keep.extend(ancestors.iter().copied())
                    }
                }
                Row::Server(..) => keep.extend(ancestors.iter().copied()),
            }
        }
        result.retain(|r| !matches!(r,Row::Folder(g,_) if !keep.contains(&g.id)));
    }
    result
}

pub(super) struct Editor {
    id: Option<String>,
    original: String,
    name: Entity<SimpleTextField>,
    note: Option<Entity<SimpleTextField>>,
    group: Option<String>,
    deleting: bool,
    focus: gpui::FocusHandle,
}

impl Workspace {
    pub(super) fn edit(&mut self, index: Option<usize>, w: &mut Window, cx: &mut Context<Self>) {
        if self.loading || self.connecting_ssh || self.prompt.is_some() {
            return;
        }
        let row = index.and_then(|i| self.matches(cx).get(i).copied());
        if index.is_some()
            && (row.is_none() || matches!(row,Some(Row::Folder(g,_)) if g.id==DEFAULT_GROUP_ID))
        {
            return;
        }
        let (original, note, group) = match row {
            Some(Row::Server(p, _)) => (
                p.name.clone(),
                Some(p.note.clone().unwrap_or_default()),
                Some(p.group_id.clone()),
            ),
            Some(Row::Folder(g, _)) => (g.name.clone(), None, g.parent_group_id.clone()),
            None => (String::new(), None, None),
        };
        let name = cx.new(|cx| SimpleTextField::new(&original, "名称", false, cx));
        let note = note.map(|value| cx.new(|cx| SimpleTextField::new(&value, "备注", false, cx)));
        let id = row.map(Row::id);
        w.focus(&name.read(cx).focus_handle(cx));
        self.editor = Some(Editor {
            id,
            original,
            name,
            note,
            group,
            deleting: false,
            focus: cx.focus_handle(),
        });
        self.asset_error = None;
        cx.notify();
    }

    fn close_editor(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.editor = None;
        self.asset_error = None;
        w.focus(&self.asset_filter.read(cx).focus_handle(cx));
        cx.notify();
    }

    fn submit_edit(&mut self, cx: &mut Context<Self>) {
        let Some(e) = &self.editor else { return };
        if self.loading {
            return;
        }
        let name = e.name.read(cx).value();
        let change = match (&e.id, &e.note, e.deleting) {
            (Some(id), _, true) => Change::Delete(id.clone(), e.note.is_some()),
            (Some(id), Some(note), false) => Change::Metadata {
                id: id.clone(),
                name,
                note: note.read(cx).value(),
                group: e.group.clone().unwrap_or_default(),
            },
            (_, None, false) => Change::Group(GroupNameRequest {
                id: e.id.clone(),
                name,
                parent_group_id: e.group.clone(),
            }),
            _ => return,
        };
        self.refresh(Some(change), cx);
    }

    pub(super) fn editor_view(
        &self,
        e: &Editor,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let server = e.note.is_some();
        let default = !server && e.id.as_deref() == Some(DEFAULT_GROUP_ID);
        let deleting = e.deleting;
        let busy = self.loading;
        if deleting || busy {
            w.focus(&e.focus)
        }
        let mut choices = vec![];
        if !server {
            choices.push((None, "顶层".to_owned(), 0));
        }
        if let Some(data) = &self.assets {
            for row in rows(data, &HashSet::new(), "") {
                if let Row::Folder(g, d) = row
                    && (server || Some(&g.id) != e.id.as_ref())
                {
                    choices.push((Some(g.id.clone()), g.name.clone(), d));
                }
            }
        }
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::bg_app())
            .text_color(theme::text_primary())
            .text_size(px(13.))
            .track_focus(&e.focus)
            .capture_key_down(cx.listener(move |v, event: &gpui::KeyDownEvent, w, cx| {
                if busy {
                    cx.stop_propagation();
                    return;
                }
                match event.keystroke.key.as_str() {
                    "escape" => v.close_editor(w, cx),
                    "enter"
                        if !event.is_held && (!deleting || event.keystroke.modifiers.control) =>
                    {
                        v.submit_edit(cx)
                    }
                    "tab" => {
                        if let Some(e) = &v.editor
                            && let Some(note) = &e.note
                            && !deleting
                        {
                            let f = e.name.read(cx).focus_handle(cx);
                            if f.is_focused(w) {
                                w.focus(&note.read(cx).focus_handle(cx))
                            } else {
                                w.focus(&f)
                            }
                        }
                    }
                    _ => return,
                }
                cx.stop_propagation()
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(420.))
                    .p(px(18.))
                    .gap(px(9.))
                    .rounded(px(14.))
                    .border_1()
                    .border_color(theme::border_subtle())
                    .bg(theme::bg_surface())
                    .child(if deleting {
                        "确认删除"
                    } else if server {
                        "编辑连接"
                    } else if e.id.is_none() {
                        "新建分组"
                    } else {
                        "编辑分组"
                    })
                    .when(deleting, |d| {
                        d.child(div().text_color(theme::danger()).child(e.original.clone()))
                            .child(if server {
                                "删除此连接及其专属凭据，无法撤销。"
                            } else {
                                "子分组上移一级，连接移入父分组或默认分组。"
                            })
                    })
                    .when(!deleting, |d| {
                        d.child("名称")
                            .child(e.name.clone())
                            .when_some(e.note.clone(), |d, n| d.child("备注").child(n))
                            .child(if server { "所属分组" } else { "父分组" })
                            .child(
                                div()
                                    .id("groups")
                                    .max_h(px(150.))
                                    .overflow_y_scroll()
                                    .children(choices.into_iter().enumerate().map(
                                        |(i, (id, name, depth))| {
                                            let active = id == e.group;
                                            div()
                                                .id(("option", i))
                                                .pl(px(8. + depth as f32 * 12.))
                                                .py(px(4.))
                                                .truncate()
                                                .cursor_pointer()
                                                .hover(|d| d.bg(theme::bg_elevated()))
                                                .when(active, |d| {
                                                    d.text_color(theme::accent_bright())
                                                })
                                                .child(format!(
                                                    "{} {name}",
                                                    if active { "●" } else { "○" }
                                                ))
                                                .on_click(cx.listener(move |v, _, _, cx| {
                                                    if !v.loading
                                                        && let Some(e) = &mut v.editor
                                                    {
                                                        e.group = id.clone();
                                                        cx.notify()
                                                    }
                                                }))
                                        },
                                    )),
                            )
                    })
                    .children(
                        self.asset_error
                            .clone()
                            .map(|msg| div().text_color(theme::danger()).child(msg)),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.))
                            .when(!busy && !deleting && !default && e.id.is_some(), |d| {
                                d.child(
                                    Self::action_button("delete", "删除", false)
                                        .text_color(theme::danger())
                                        .on_click(cx.listener(|v, _, _, cx| {
                                            if let Some(e) = &mut v.editor {
                                                e.deleting = true;
                                                v.asset_error = None;
                                                cx.notify()
                                            }
                                        })),
                                )
                            })
                            .when(!busy, |d| {
                                d.child(
                                    Self::action_button("cancel-edit", "取消", false)
                                        .on_click(cx.listener(|v, _, w, cx| v.close_editor(w, cx))),
                                )
                            })
                            .child(
                                Self::action_button(
                                    "apply",
                                    if busy {
                                        "处理中"
                                    } else if deleting {
                                        "确认删除"
                                    } else {
                                        "保存"
                                    },
                                    !deleting,
                                )
                                .when(deleting, |d| {
                                    d.bg(theme::danger()).text_color(theme::bg_app())
                                })
                                .on_click(cx.listener(|v, _, _, cx| v.submit_edit(cx))),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_reveals_collapsed_ancestors_without_changing_expansion() {
        let dir = tempfile::tempdir().unwrap();
        let bridge = TokioBridge::new().unwrap();
        let (core, _rx) = bridge.start_core_services(dir.path().into(), dir.path().into());
        let store = &core.assets;
        let group = store
            .save_group(GroupNameRequest {
                id: None,
                name: "Lab".into(),
                parent_group_id: Some(DEFAULT_GROUP_ID.into()),
            })
            .unwrap();
        let mut req = assets::profile("alpha.test".into(), 22, "dev".into(), AuthType::Password);
        req.group_id = group.id.clone();
        store.save_connection(req).unwrap();
        let data = store.snapshot().unwrap();
        let collapsed = HashSet::from([DEFAULT_GROUP_ID.to_owned()]);
        assert_eq!(rows(&data, &collapsed, "").len(), 1);
        for q in ["ALPHA", "lab", "dev"] {
            assert!(matches!(
                rows(&data, &collapsed, q).as_slice(),
                [Row::Folder(_, 0), Row::Folder(_, 1), Row::Server(_, 2)]
            ));
        }
        assert!(rows(&data, &collapsed, "missing").is_empty());
        assert_eq!(rows(&data, &collapsed, "").len(), 1);
        store.delete_group(&group.id).unwrap();
        assert_eq!(
            store.snapshot().unwrap().connections[0].group_id,
            DEFAULT_GROUP_ID
        );
    }
}
