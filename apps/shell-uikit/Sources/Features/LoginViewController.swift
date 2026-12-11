import UIKit

final class LoginViewController: UIViewController {
    private let titleLabel = UILabel()
    private let subtitleLabel = UILabel()
    private let nameField = UITextField()
    private let loginButton = UIButton(type: .system)
    private let spinner = UIActivityIndicatorView(style: .medium)

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = QZTheme.background
        navigationItem.title = "Quartz"

        titleLabel.text = "Quartz"
        titleLabel.font = .systemFont(ofSize: 34, weight: .bold)
        titleLabel.textAlignment = .center

        subtitleLabel.text = "iOS 原生启动器 · 离线登录"
        subtitleLabel.font = .preferredFont(forTextStyle: .subheadline)
        subtitleLabel.textColor = .secondaryLabel
        subtitleLabel.textAlignment = .center

        nameField.placeholder = "游戏名（3-16 位字母/数字/下划线）"
        nameField.borderStyle = .roundedRect
        nameField.autocapitalizationType = .none
        nameField.autocorrectionType = .no
        nameField.returnKeyType = .done
        nameField.delegate = self
        nameField.backgroundColor = .secondarySystemGroupedBackground

        loginButton.setTitle("离线登录", for: .normal)
        loginButton.titleLabel?.font = .preferredFont(forTextStyle: .headline)
        loginButton.backgroundColor = QZTheme.accent
        loginButton.setTitleColor(.white, for: .normal)
        loginButton.layer.cornerRadius = 12
        loginButton.heightAnchor.constraint(equalToConstant: 48).isActive = true
        loginButton.addTarget(self, action: #selector(login), for: .touchUpInside)

        spinner.hidesWhenStopped = true
        spinner.color = .white

        let stack = UIStackView(arrangedSubviews: [titleLabel, subtitleLabel, nameField, loginButton])
        stack.axis = .vertical
        stack.spacing = 16
        stack.setCustomSpacing(32, after: subtitleLabel)
        view.addSubview(stack)
        stack.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor, constant: 28),
            stack.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor, constant: -28),
            stack.centerYAnchor.constraint(equalTo: view.centerYAnchor, constant: -40),
        ])

        loginButton.addSubview(spinner)
        spinner.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            spinner.centerXAnchor.constraint(equalTo: loginButton.centerXAnchor),
            spinner.centerYAnchor.constraint(equalTo: loginButton.centerYAnchor),
        ])
    }

    @objc private func login() {
        guard let name = nameField.text?.trimmingCharacters(in: .whitespacesAndNewlines), !name.isEmpty else {
            qzAlert("请输入游戏名")
            return
        }
        setBusy(true)
        DispatchQueue.global().async { [weak self] in
            guard let self else { return }
            do {
                _ = try self.client.offlineLogin(name: name)
                try AppEnvironment.shared.reloadAccounts()
                DispatchQueue.main.async {
                    self.setBusy(false)
                    (UIApplication.shared.delegate as? AppDelegate)?.showMain()
                }
            } catch {
                DispatchQueue.main.async {
                    self.setBusy(false)
                    self.qzError(error)
                }
            }
        }
    }

    private var client: CoreClient { AppEnvironment.shared.client }

    private func setBusy(_ busy: Bool) {
        loginButton.isEnabled = !busy
        nameField.isEnabled = !busy
        if busy { spinner.startAnimating() } else { spinner.stopAnimating() }
        loginButton.setTitle(busy ? "" : "离线登录", for: .normal)
    }
}

extension LoginViewController: UITextFieldDelegate {
    func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        textField.resignFirstResponder()
        login()
        return true
    }
}
