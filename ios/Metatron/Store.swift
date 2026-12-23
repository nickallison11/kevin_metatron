import SwiftUI

enum Role: Hashable { case founder, investor, connector }
enum AppTab: Hashable { case dashboard, browse, network, profile, kevin }

/// Which screen is showing.
@Observable final class Store {
    let role: Role
    var tab: AppTab = .kevin
    /// The part of the profile being edited.
    var editing: ProfilePart?
    init(role: Role) { self.role = role }

    func edit(_ part: ProfilePart) { tab = .profile; editing = part }
}
