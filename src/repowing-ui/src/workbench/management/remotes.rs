use super::*;
use crate::ui::menu::ContextMenuExt;
use gpui_kit::component::WindowExt;
#[cfg(target_os = "macos")]
use repowing_core::credentials::macos;

pub(super) fn verify_remote(root: &Path, expected: &Remote) -> AppResult<()> {
    if !git::remotes(root)?.contains(expected) {
        return Err(AppError::new("远程库或地址已变化", "请刷新后重新确认目标"));
    }
    Ok(())
}

impl Workbench {
    pub(super) fn remote_list(
        &self,
        remotes: &[Remote],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.busy.is_some() || self.refresh_required;
        let scroll = w.use_state(cx, |_, _| ScrollHandle::new());
        let mut list = v_flex()
            .id("remotes")
            .flex_1()
            .min_h_0()
            .track_scroll(scroll.read(cx))
            .overflow_y_scroll()
            .child(
                h_flex()
                    .flex_none()
                    .p_3()
                    .gap_2()
                    .child(div().flex_1().child(format!("{} 个远程库", remotes.len())))
                    .child(
                        ui::button("add-remote")
                            .small()
                            .primary()
                            .label("添加远程库")
                            .disabled(busy)
                            .on_click(cx.listener(|s, _, w, cx| s.edit_remote(None, w, cx))),
                    ),
            );
        if remotes.is_empty() {
            list = list.child(
                div()
                    .px_3()
                    .text_color(cx.theme().muted_foreground)
                    .child("请输入 HTTPS、SSH 地址或本地 Git 仓库路径。"),
            );
        }
        for (i, remote) in remotes.iter().enumerate() {
            let owner = menus::Menu(cx.weak_entity(), self.layout_id);
            let edit = remote.clone();
            let query = remote.clone();
            let remove = remote.clone();
            let detail = format!(
                "将移除 {} 的本地配置、跟踪引用和不再使用的凭据。远程服务器上的内容保留。",
                remote.name
            );
            let header =
                h_flex()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(remote.name.clone()),
                    )
                    .child(
                        tool(("edit-remote", i), IconName::Pencil, "编辑远程库")
                            .disabled(busy)
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.edit_remote(Some(edit.clone()), w, cx)
                            })),
                    )
                    .child(
                        tool(("remove-remote", i), IconName::Trash, "移除远程库")
                            .disabled(busy)
                            .on_click(cx.listener(move |s, _, w, cx| {
                                let remote = remove.clone();
                                s.confirm_as(
                                    ButtonVariant::Danger,
                                    "移除远程库？",
                                    &detail,
                                    w,
                                    cx,
                                    move |s, w, cx| {
                                        s.change_remote(Some(remote), None, w, cx);
                                    },
                                );
                            })),
                    );
            let mut card = v_flex()
                .id(("remote-card", i))
                .test_support()
                .mx_3()
                .mb_3()
                .p_3()
                .gap_2()
                .flex_none()
                .border_1()
                .rounded(ui::RADIUS)
                .border_color(cx.theme().border)
                .context_menu(&self.popup, move |menu, _, _| {
                    let remote = query.clone();
                    menu.item(
                        owner
                            .action("查看远程分支", move |s, w, cx| {
                                s.query_remote_branches(remote.clone(), w, cx)
                            })
                            .disabled(busy || query.fetch_urls.len() != 1),
                    )
                })
                .child(header);
            let shared = remote.fetch_urls == remote.push_urls;
            for push in [false, true] {
                if push && shared {
                    continue;
                }
                let (urls, id) = if push {
                    (&remote.push_urls, "push-credential")
                } else {
                    (&remote.fetch_urls, "fetch-credential")
                };
                let (label, tip) = if shared {
                    ("提取与推送", "管理远程库凭据")
                } else if push {
                    ("推送", "管理推送地址的凭据")
                } else {
                    ("提取", "管理提取地址的凭据")
                };
                let target = remote.clone();
                let tip = if urls.len() == 1 {
                    tip
                } else {
                    "请先将多个地址拆分为独立远程库"
                };
                let row = h_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(cx.theme().muted_foreground)
                            .child(label),
                    )
                    .child(
                        v_flex().flex_1().min_w_0().children(
                            urls.iter()
                                .map(|url| div().text_ellipsis().child(url.clone())),
                        ),
                    );
                #[cfg(target_os = "macos")]
                let row = row.when(urls.len() == 1 && macos::github_https(&urls[0]), |row| {
                    let target = remote.clone();
                    let id = if push { "github-push" } else { "github-fetch" };
                    row.child(
                        ui::button((id, i))
                            .small()
                            .ghost()
                            .label("GitHub 授权")
                            .tooltip("通过浏览器登录或重新授权")
                            .disabled(busy)
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.github_login(target.clone(), push, w, cx)
                            })),
                    )
                });
                card = card.child(
                    row.child(
                        tool((id, i), IconName::KeyRound, tip)
                            .disabled(busy || urls.len() != 1)
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.read_credential(target.clone(), push, w, cx)
                            })),
                    ),
                );
            }
            list = list.child(card);
        }
        v_flex()
            .flex_1()
            .min_h_0()
            .child(list)
            .child(ui::scrollbar(scroll.read(cx)))
            .into_any_element()
    }

    fn edit_remote(&mut self, original: Option<Remote>, w: &mut Window, cx: &mut Context<Self>) {
        let old = original.as_ref();
        let many = old.is_some_and(|r| r.fetch_urls.len() > 1 || r.push_urls.len() > 1);
        let name = cx.new(|cx| {
            InputState::new(w, cx)
                .default_value(old.map_or_else(|| "origin".to_owned(), |r| r.name.clone()))
        });
        let fetch = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder("HTTPS、SSH 地址或本地路径")
                .default_value(old.map(|r| r.url.clone()).unwrap_or_default())
        });
        let push = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder("留空时使用提取地址")
                .default_value(
                    old.filter(|r| r.url != r.push_url)
                        .map(|r| r.push_url.clone())
                        .unwrap_or_default(),
                )
        });
        let owner = cx.weak_entity();
        ui::dialog::open(w, cx, move |dialog, _, _| {
            let owner = owner.clone();
            let original = original.clone();
            let (name, fetch, push) = (name.clone(), fetch.clone(), push.clone());
            dialog
                .width(px(510.))
                .title(if original.is_some() {
                    "编辑远程库"
                } else {
                    "添加远程库"
                })
                .description(if many {
                    "此远程库有多个地址。保存将覆盖原有地址，仅保留下方的提取和推送地址。"
                } else {
                    "请使用不含密码的地址。保存后可单独设置 HTTP(S) 凭据。"
                })
                .child(
                    ui::dialog::fields()
                        .child("远程名称")
                        .child(Input::new(&name).id("remote-name"))
                        .child("提取地址")
                        .child(Input::new(&fetch).id("remote-fetch"))
                        .child("推送地址")
                        .child(Input::new(&push).id("remote-push")),
                )
                .confirm()
                .when(many, |d| d.ok_variant(ButtonVariant::Danger))
                .ok_text(if many { "覆盖并保存" } else { "保存" })
                .on_ok(move |_, w, cx| {
                    for (field, hint) in [(&name, "请输入远程名称"), (&fetch, "请输入提取地址")]
                    {
                        if field.read(cx).value().trim().is_empty() {
                            return Self::invalid_field(&owner, field, hint, w, cx);
                        }
                    }
                    let input = RemoteInput {
                        original_name: original.as_ref().map(|r| r.name.clone()),
                        name: name.read(cx).value().trim().to_owned(),
                        url: fetch.read(cx).value().trim().to_owned(),
                        push_url: push.read(cx).value().trim().to_owned(),
                    };
                    let _ = owner.update(cx, |s, cx| {
                        s.change_remote(original.clone(), Some(input), w, cx)
                    });
                    true
                })
        });
    }

    fn change_remote(
        &mut self,
        original: Option<Remote>,
        input: Option<RemoteInput>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let old = original.as_ref().map(|r| r.name.clone());
        let new = input.as_ref().map(|r| r.name.clone());
        self.mutate_then(
            "正在更新远程库…",
            w,
            cx,
            move |root, _| {
                if let Some(remote) = &original {
                    verify_remote(root, remote)?;
                }
                match (input, original) {
                    (Some(input), _) => git::save_remote(root, input),
                    (None, Some(remote)) => git::remove_remote(root, &remote.name),
                    _ => Err(AppError::new("未选择远程库", "")),
                }
            },
            Mutation::Local,
            move |s, cx| {
                let (Some(repo), Some(old)) = (&s.repo, old) else {
                    return;
                };
                if new.as_ref() == Some(&old) {
                    return;
                }
                if s.prefs.push_remotes.get(&repo.path) == Some(&old) {
                    if let Some(name) = &new {
                        s.prefs.push_remotes.insert(repo.path.clone(), name.clone());
                    } else {
                        s.prefs.push_remotes.remove(&repo.path);
                    }
                }
                if let Some(set) = s.prefs.favorite_branches.get_mut(&repo.path) {
                    update_remote_refs(set, &repo.remotes, &old, new.as_deref());
                }
                update_remote_refs(&mut s.layout.collapsed, &repo.remotes, &old, new.as_deref());
                s.persist(cx);
            },
        );
    }

    #[cfg(target_os = "macos")]
    fn github_login(&mut self, remote: Remote, push: bool, w: &mut Window, cx: &mut Context<Self>) {
        let install = !macos::manager_available();
        let detail = if install {
            "将从 GitHub 下载 Git Credential Manager，验证后安装到 ~/.local/share/repowing/gcm，再打开浏览器登录。不修改全局 Git 配置。"
        } else {
            "将打开浏览器登录 GitHub。授权成功后，当前会话会优先使用该授权，保留已保存的凭据。"
        };
        self.confirm(
            "通过浏览器授权 GitHub？",
            detail,
            w,
            cx,
            move |s, w, cx| {
                let Some(task) = s.begin_task(cx) else { return };
                s.read(
                    "正在准备 GitHub 授权…",
                    w,
                    cx,
                    move |root| {
                        verify_remote(root, &remote)?;
                        git::github_login(root, &remote.name, push, install, &task)
                    },
                    |s, action, _, _| {
                        s.log(&action.message);
                        s.notice(Notice::Success, action.message);
                    },
                );
            },
        );
    }

    fn read_credential(
        &mut self,
        remote: Remote,
        push: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = remote.clone();
        self.read(
            "正在读取凭据状态…",
            w,
            cx,
            move |root| {
                verify_remote(root, &target)?;
                git::remote_credential(root, &target.name, push)
            },
            move |s, info, w, cx| s.credential_dialog(remote, push, info, w, cx),
        );
    }

    fn credential_dialog(
        &mut self,
        remote: Remote,
        push: bool,
        info: CredentialInfo,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let url = if push {
            remote.push_url.clone()
        } else {
            remote.url.clone()
        };
        let title = format!("{} 的凭据", remote.name);
        if !info.supported {
            ui::dialog::open(w, cx, move |d, _, _| {
                d.title(title.clone())
                    .description("SSH 使用系统密钥和 SSH Agent，本地路径无需凭据。")
                    .child(url.clone())
                    .ok_text("关闭")
            });
            return;
        }
        let user = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder("用户名")
                .default_value(info.username)
        });
        #[cfg(target_os = "macos")]
        let github = macos::github_https(&url);
        #[cfg(not(target_os = "macos"))]
        let github = false;
        let password = cx.new(|cx| {
            InputState::new(w, cx).masked(true).placeholder(if github {
                "GitHub 个人访问令牌"
            } else if info.saved {
                "输入新密码或令牌以替换原凭据"
            } else {
                "密码或访问令牌"
            })
        });
        let owner = cx.weak_entity();
        let description = if info.saved {
            "已有凭据。相同地址共用当前仓库的凭据。"
        } else {
            "尚未保存凭据。保存后将使用系统凭据库。"
        };
        let description = if github {
            format!(
                "{description} GitHub 不接受账户密码。令牌被拒绝后将依次尝试 Git 凭据助手和浏览器授权。"
            )
        } else {
            description.to_owned()
        };
        let detail = format!("{url}\n当前仓库中使用相同地址的远程库将恢复使用 Git 凭据助手。");
        ui::dialog::open(w, cx, move |dialog, _, _| {
            let owner = owner.clone();
            let target = remote.clone();
            let user = user.clone();
            let password = password.clone();
            dialog
                .width(px(480.))
                .title(title.clone())
                .description(description.clone())
                .child(
                    ui::dialog::fields()
                        .child(url.clone())
                        .child(Input::new(&user).id("credential-user"))
                        .child(Input::new(&password).id("credential-password"))
                        .when(info.saved, |fields| {
                            let owner = owner.clone();
                            let target = target.clone();
                            let detail = detail.clone();
                            fields.child(
                                ui::button("remove-credential")
                                    .small()
                                    .ghost()
                                    .label("移除凭据")
                                    .on_click(move |_, w, cx| {
                                        w.close_dialog(cx);
                                        let target = target.clone();
                                        let _ = owner.update(cx, |s, cx| {
                                            s.confirm_as(
                                                ButtonVariant::Danger,
                                                "移除此地址的凭据？",
                                                &detail,
                                                w,
                                                cx,
                                                move |s, w, cx| {
                                                    s.change_credential(target, push, None, w, cx)
                                                },
                                            );
                                        });
                                    }),
                            )
                        }),
                )
                .confirm()
                .ok_text("保存凭据")
                .on_ok(move |_, w, cx| {
                    let name = user.read(cx).value().trim().to_string();
                    if name.is_empty() {
                        return Self::invalid_field(&owner, &user, "请输入用户名", w, cx);
                    }
                    let secret = password.read(cx).value().to_string();
                    if secret.is_empty() {
                        return Self::invalid_field(
                            &owner,
                            &password,
                            if github {
                                "请输入 GitHub 个人访问令牌"
                            } else {
                                "请输入密码或访问令牌"
                            },
                            w,
                            cx,
                        );
                    }
                    password.update(cx, |v, cx| v.set_value("", w, cx));
                    let _ = owner.update(cx, |s, cx| {
                        s.change_credential(target.clone(), push, Some((name, secret)), w, cx)
                    });
                    true
                })
        });
    }

    fn change_credential(
        &mut self,
        remote: Remote,
        push: bool,
        replacement: Option<(String, String)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.read(
            "正在更新系统凭据…",
            w,
            cx,
            move |root| {
                verify_remote(root, &remote)?;
                match replacement {
                    Some((user, secret)) => {
                        git::save_credential(root, &remote.name, push, user, secret)
                    }
                    None => git::remove_credential(root, &remote.name, push),
                }
            },
            |s, action, _, _| {
                s.log(&action.message);
                s.notice(Notice::Success, action.message);
            },
        );
    }
}

fn update_remote_refs(
    set: &mut std::collections::BTreeSet<String>,
    remotes: &[Remote],
    old: &str,
    new: Option<&str>,
) {
    let prefix = format!("refs/remotes/{old}");
    // Remote names may themselves contain slashes. Keep more specific remotes intact.
    let nested = remotes
        .iter()
        .filter(|r| r.name.starts_with(&format!("{old}/")))
        .map(|r| format!("refs/remotes/{}", r.name))
        .collect::<Vec<_>>();
    let mut migrated = Vec::new();
    set.retain(|key| {
        let Some(suffix) = key
            .strip_prefix(&prefix)
            .filter(|s| s.is_empty() || s.starts_with('/'))
        else {
            return true;
        };
        if nested
            .iter()
            .any(|name| key == name || key.strip_prefix(name).is_some_and(|s| s.starts_with('/')))
        {
            return true;
        }
        if let Some(name) = new {
            migrated.push(format!("refs/remotes/{name}{suffix}"));
        }
        false
    });
    set.extend(migrated);
}
