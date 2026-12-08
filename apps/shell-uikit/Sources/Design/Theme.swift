import UIKit

enum QZTheme {
    static let accent = UIColor.systemBlue
    static let background = UIColor.systemGroupedBackground
    static let card = UIColor.secondarySystemGroupedBackground
    static let text = UIColor.label
    static let secondary = UIColor.secondaryLabel
    static let separator = UIColor.separator

    static let title = UIFont.preferredFont(forTextStyle: .title2)
    static let body = UIFont.preferredFont(forTextStyle: .body)
    static let mono = UIFont.monospacedSystemFont(ofSize: 13, weight: .regular)

    static func apply(to nav: UINavigationController) {
        let appearance = UINavigationBarAppearance()
        appearance.configureWithDefaultBackground()
        appearance.titleTextAttributes = [.foregroundColor: text]
        nav.navigationBar.standardAppearance = appearance
        nav.navigationBar.scrollEdgeAppearance = appearance
        nav.navigationBar.tintColor = accent
    }
}

extension UIColor {
    static var qzBackground: UIColor { QZTheme.background }
}
