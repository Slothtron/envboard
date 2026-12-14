//! 界面反馈的纯状态模型：宿主连接、读取、写入、页面各有一个错误槽。
//!
//! 成功只清自己的槽：读到新快照不能证明上一次写入成功，写入成功也不能清掉
//! 另一个页面的读取失败。只有宿主启动失败会点亮标题栏的「连接异常」。

use envboard_engine::Error;

use crate::model::Route;

/// 错误来自哪条通道。通道同时是清除权限：成功只能清自己的错误。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Connection,
    Read,
    Write,
    Page,
}

/// 一条保留完整错误信封的反馈。`field` 不丢、不参与通道判定。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub title: &'static str,
    pub error: Error,
}

impl Notice {
    /// 状态条用的一行：保持既有无字段错误的 `code · message`，字段错误附路径。
    pub fn line(&self) -> String {
        let head = format!("{} · {}", self.error.code.as_str(), self.error.message);
        match &self.error.field {
            Some(field) => format!("{head}（{field}）"),
            None => head,
        }
    }
}

/// 四通道反馈。默认没有错误；连接状态只由 [`Channel::Connection`] 决定。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Feedback {
    pub connection: Option<Notice>,
    pub read: Option<Notice>,
    pub write: Option<Notice>,
    pub page: Option<Notice>,
}

impl Feedback {
    pub fn set(&mut self, channel: Channel, title: &'static str, error: Error) {
        let slot = match channel {
            Channel::Connection => &mut self.connection,
            Channel::Read => &mut self.read,
            Channel::Write => &mut self.write,
            Channel::Page => &mut self.page,
        };
        let notice = Notice { title, error };
        // 同一个失败重复到达只保留一份，不能反复触发同一件事的提示。
        if slot.as_ref() != Some(&notice) {
            *slot = Some(notice);
        }
    }

    pub fn clear(&mut self, channel: Channel) {
        match channel {
            Channel::Connection => self.connection = None,
            Channel::Read => self.read = None,
            Channel::Write => self.write = None,
            Channel::Page => self.page = None,
        }
    }

    pub fn channel(&self, channel: Channel) -> Option<&Notice> {
        match channel {
            Channel::Connection => self.connection.as_ref(),
            Channel::Read => self.read.as_ref(),
            Channel::Write => self.write.as_ref(),
            Channel::Page => self.page.as_ref(),
        }
    }

    /// 状态条中段当前该显示哪条。页面错误只盖过同一屏的读取错误；
    /// 宿主连接故障始终优先，写错误最后，避免普通写入失败伪装成断连。
    pub fn active(&self, route: Route) -> Option<&Notice> {
        self.active_channel(route).map(|(_, notice)| notice)
    }

    /// `route` 决定谁盖过谁：证书与抓包、以及规则/代理页的页面错误
    /// 直接对应屏上内容，比环境列表的读取错误更该先显示；实例页反过来
    /// （见 `Route::page_error_first`，与旧 page×section 逐项等价）。
    pub fn active_channel(&self, route: Route) -> Option<(Channel, &Notice)> {
        let page_error_first = route.page_error_first();
        let scoped = if page_error_first {
            self.page
                .as_ref()
                .map(|notice| (Channel::Page, notice))
                .or(self.read.as_ref().map(|notice| (Channel::Read, notice)))
        } else {
            self.read
                .as_ref()
                .map(|notice| (Channel::Read, notice))
                .or(self.page.as_ref().map(|notice| (Channel::Page, notice)))
        };
        self.connection
            .as_ref()
            .map(|notice| (Channel::Connection, notice))
            .or(scoped)
            .or(self.write.as_ref().map(|notice| (Channel::Write, notice)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(field: Option<&str>) -> Error {
        let error = Error::internal_error("boom");
        Error {
            field: field.map(str::to_owned),
            ..error
        }
    }

    #[test]
    fn connection_is_independent_from_read_write_and_page_errors() {
        let mut feedback = Feedback::default();
        feedback.set(Channel::Write, "操作未生效", error(None));
        assert!(feedback.connection.is_none());
        assert!(
            feedback
                .active(Route::Instances)
                .is_some_and(|notice| notice.title == "操作未生效")
        );

        feedback.set(Channel::Connection, "宿主启动失败", error(None));
        assert!(
            feedback
                .active(Route::Instances)
                .is_some_and(|notice| notice.title == "宿主启动失败")
        );
    }

    #[test]
    fn read_success_does_not_clear_write_error() {
        let mut feedback = Feedback::default();
        feedback.set(Channel::Write, "操作未生效", error(None));
        feedback.set(Channel::Read, "数据面读取失败", error(None));
        feedback.clear(Channel::Read);
        assert!(feedback.read.is_none());
        assert_eq!(
            feedback.active(Route::Instances).map(|notice| notice.title),
            Some("操作未生效")
        );
    }

    #[test]
    fn write_success_does_not_clear_read_or_page_error() {
        let mut feedback = Feedback::default();
        feedback.set(Channel::Read, "数据面读取失败", error(None));
        feedback.set(Channel::Page, "证书页读取失败", error(None));
        feedback.clear(Channel::Write);
        assert!(feedback.read.is_some());
        assert!(feedback.page.is_some());
    }

    #[test]
    fn success_clears_only_its_corresponding_slot() {
        let mut feedback = Feedback::default();
        for channel in [
            Channel::Connection,
            Channel::Read,
            Channel::Write,
            Channel::Page,
        ] {
            feedback.set(channel, "失败", error(None));
        }
        feedback.clear(Channel::Page);
        assert!(feedback.connection.is_some());
        assert!(feedback.read.is_some());
        assert!(feedback.write.is_some());
        assert!(feedback.page.is_none());
    }

    #[test]
    fn errors_keep_their_field_and_title() {
        let mut feedback = Feedback::default();
        feedback.set(
            Channel::Write,
            "操作未生效",
            error(Some("environment.listen.port")),
        );
        let notice = feedback.channel(Channel::Write).unwrap();
        assert_eq!(
            notice.error.field.as_deref(),
            Some("environment.listen.port")
        );
        assert_eq!(
            notice.line(),
            "internal_error · boom（environment.listen.port）"
        );
    }

    #[test]
    fn disconnected_write_channel_is_a_write_failure_not_a_host_outage() {
        let mut feedback = Feedback::default();
        feedback.set(
            Channel::Write,
            "操作未生效",
            Error::internal_error("启动失败：回传通道已断开"),
        );
        assert!(feedback.connection.is_none());
        assert_eq!(
            feedback.active(Route::Instances).unwrap().title,
            "操作未生效"
        );
    }

    #[test]
    fn route_decides_read_vs_page_priority() {
        // 侧栏迁移（EB-UI-SIDEBAR-01）：六路优先级与旧 page×section 等价——
        // 实例路读取盖页面，其余五路页面盖读取。
        let mut feedback = Feedback::default();
        feedback.set(Channel::Read, "读取失败", error(None));
        feedback.set(Channel::Page, "页面失败", error(None));
        assert_eq!(feedback.active(Route::Instances).unwrap().title, "读取失败");
        for route in [
            Route::Rules,
            Route::Proxies,
            Route::Capabilities,
            Route::Capture,
            Route::Certificate,
        ] {
            assert_eq!(
                feedback.active(route).unwrap().title,
                "页面失败",
                "{route:?}"
            );
        }
        // 连接故障在任一路都最高。
        feedback.set(Channel::Connection, "宿主启动失败", error(None));
        for route in [
            Route::Instances,
            Route::Rules,
            Route::Proxies,
            Route::Capabilities,
            Route::Capture,
            Route::Certificate,
        ] {
            assert_eq!(
                feedback.active(route).unwrap().title,
                "宿主启动失败",
                "{route:?}"
            );
        }
    }

    #[test]
    fn repeated_failure_keeps_one_notice() {
        let mut feedback = Feedback::default();
        feedback.set(Channel::Read, "数据面读取失败", error(None));
        feedback.set(Channel::Read, "数据面读取失败", error(None));
        assert_eq!(
            feedback,
            Feedback {
                read: Some(Notice {
                    title: "数据面读取失败",
                    error: error(None),
                }),
                ..Feedback::default()
            }
        );
    }
}
