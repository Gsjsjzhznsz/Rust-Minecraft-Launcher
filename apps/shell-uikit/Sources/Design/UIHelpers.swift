import UIKit

extension UIViewController {
    func qzAlert(_ title: String, _ message: String? = nil, completion: (() -> Void)? = nil) {
        let alert = UIAlertController(title: title, message: message, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "好", style: .default) { _ in completion?() })
        present(alert, animated: true)
    }

    func qzError(_ error: Error, completion: (() -> Void)? = nil) {
        qzAlert("出错了", error.localizedDescription, completion: completion)
    }

    func qzConfirm(_ title: String, _ message: String, action: String = "继续", handler: @escaping () -> Void) {
        let alert = UIAlertController(title: title, message: message, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "取消", style: .cancel))
        alert.addAction(UIAlertAction(title: action, style: .default) { _ in handler() })
        present(alert, animated: true)
    }
}

enum QZFormat {
    static func bytes(_ n: Int64?) -> String {
        guard let n, n > 0 else { return "未知" }
        let fmt = ByteCountFormatter()
        fmt.countStyle = .file
        return fmt.string(fromByteCount: n)
    }

    static func date(_ ms: UInt64) -> String {
        guard ms > 0 else { return "" }
        let f = DateFormatter()
        f.dateFormat = "MM-dd HH:mm"
        return f.string(from: Date(timeIntervalSince1970: TimeInterval(ms) / 1000))
    }
}

final class QZEmptyView: UIView {
    init(title: String, subtitle: String? = nil) {
        super.init(frame: .zero)
        let stack = UIStackView()
        stack.axis = .vertical
        stack.alignment = .center
        stack.spacing = 8
        let t = UILabel()
        t.text = title
        t.font = .preferredFont(forTextStyle: .headline)
        t.textColor = .secondaryLabel
        stack.addArrangedSubview(t)
        if let subtitle {
            let s = UILabel()
            s.text = subtitle
            s.font = .preferredFont(forTextStyle: .footnote)
            s.textColor = .tertiaryLabel
            s.textAlignment = .center
            s.numberOfLines = 0
            stack.addArrangedSubview(s)
        }
        addSubview(stack)
        stack.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            stack.centerXAnchor.constraint(equalTo: centerXAnchor),
            stack.centerYAnchor.constraint(equalTo: centerYAnchor),
            stack.leadingAnchor.constraint(greaterThanOrEqualTo: leadingAnchor, constant: 24),
            stack.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -24),
        ])
    }
    required init?(coder: NSCoder) { fatalError() }
}
