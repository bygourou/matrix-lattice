use super::*;

/// The rows of the people list: the joined members, then the invited ones, the ones matching
/// the filter only. The filter is lowercased once here, not per row.
pub(super) fn people_of<'a>(members: &'a [Member], filter: &str) -> Vec<&'a Member> {
    let needle = filter.to_lowercase();
    let mut rows: Vec<&Member> = members
        .iter()
        .filter(|member| member.state == MemberState::Joined && matches_filter(member, &needle))
        .collect();
    rows.extend(
        members.iter().filter(|member| {
            member.state == MemberState::Invited && matches_filter(member, &needle)
        }),
    );
    rows
}

/// Whether a member is in the people list.
pub(super) fn listed(state: MemberState) -> bool {
    matches!(state, MemberState::Joined | MemberState::Invited)
}

/// Whether the member's display name or user ID contains `needle`, ignoring the case. `needle`
/// is already lowercase; an empty one matches everyone.
pub(super) fn matches_filter(member: &Member, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    member.id.as_str().to_lowercase().contains(needle)
        || display_name(member).to_lowercase().contains(needle)
}

/// The name shown for a member: the display name, or the user ID when it has none.
pub(super) fn display_name(member: &Member) -> &str {
    member
        .display_name
        .as_deref()
        .filter(|name| !name.is_empty())
        .unwrap_or(member.id.as_str())
}

/// The power label of a level: "Admin" from 100, "Moderator" from 50, none below.
pub(super) fn power_label(level: i64) -> Option<String> {
    if level >= ADMIN_POWER {
        Some(t!("w6-panel-power-admin"))
    } else if level >= MODERATOR_POWER {
        Some(t!("w6-panel-power-moderator"))
    } else {
        None
    }
}
