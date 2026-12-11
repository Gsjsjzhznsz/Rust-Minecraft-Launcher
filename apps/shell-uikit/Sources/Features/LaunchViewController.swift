import UIKit

final class LaunchViewController: UIViewController {
    private let version: String
    private let instanceID: String?
    private let titleLabel = UILabel()
    private let statusLabel = UILabel()
    private let spinner = UIActivityIndicatorView(style: .large)
    private let logLabel = UILabel()
    private var started = false
    private var client: CoreClient { AppEnvironment.shared.client }

    init(version: String, instanceID: String?) {
        self.version = version
        self.instanceID = instanceID
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = QZTheme.background
        title = "启动游戏"
        navigationItem.rightBarButtonItem = UIBarButtonItem(title: "关闭", style: .done, target: self, action: #selector(close))

        titleLabel.text = version
        titleLabel.font = .systemFont(ofSize: 28, weight: .bold)
        titleLabel.textAlignment = .center
        statusLabel.text = "正在准备启动…"
        statusLabel.font = .preferredFont(forTextStyle: .body)
        statusLabel.textColor = .secondaryLabel
        statusLabel.textAlignment = .center
        statusLabel.numberOfLines = 0
        logLabel.font = .preferredFont(forTextStyle: .footnote)
        logLabel.textColor = .tertiaryLabel
        logLabel.textAlignment = .center
        logLabel.numberOfLines = 0
        spinner.color = QZTheme.accent
        spinner.startAnimating()

        let stack = UIStackView(arrangedSubviews: [titleLabel, spinner, statusLabel, logLabel])
        stack.axis = .vertical
        stack.spacing = 18
        stack.alignment = .center
        view.addSubview(stack)
        stack.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 28),
            stack.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -28),
            stack.centerYAnchor.constraint(equalTo: view.centerYAnchor),
        ])
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        guard !started else { return }
        started = true
        start()
    }

    private func start() {
        statusLabel.text = "正在检查 JIT / 内存 / 运行时…"
        let scale = view.window?.screen.scale ?? UIScreen.main.scale
        let w = Int32(max(1, view.bounds.width * scale))
        let h = Int32(max(1, view.bounds.height * scale))
        let surface = qz_uikit_prepare_surface(w, h)
        if surface <= 0 {
            statusLabel.text = "画面层创建失败，继续尝试启动 JVM…"
        }
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            guard let self else { return }
            let result = self.client.launch(version: self.version, instanceID: self.instanceID)
            DispatchQueue.main.async {
                switch result {
                case .success(let r):
                    self.statusLabel.text = "JVM 已启动"
                    self.logLabel.text = r.log
                    self.spinner.stopAnimating()
                case .failure(let error):
                    self.spinner.stopAnimating()
                    self.statusLabel.text = "启动失败"
                    self.qzError(error)
                }
            }
        }
    }

    @objc private func close() {
        dismiss(animated: true)
    }
}
