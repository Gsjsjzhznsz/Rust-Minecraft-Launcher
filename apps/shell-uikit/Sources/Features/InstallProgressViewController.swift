import UIKit

final class InstallProgressViewController: UIViewController {
    private let version: String
    private let titleLabel = UILabel()
    private let stageLabel = UILabel()
    private let progress = UIProgressView(progressViewStyle: .default)
    private let detailLabel = UILabel()
    private var started = false
    private var client: CoreClient { AppEnvironment.shared.client }

    init(version: String) {
        self.version = version
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = QZTheme.background
        title = "安装 \(version)"
        navigationItem.rightBarButtonItem = UIBarButtonItem(title: "关闭", style: .done, target: self, action: #selector(close))

        titleLabel.text = "正在安装 \(version)"
        titleLabel.font = .preferredFont(forTextStyle: .headline)
        titleLabel.numberOfLines = 0
        stageLabel.text = "准备中…"
        stageLabel.font = .preferredFont(forTextStyle: .subheadline)
        stageLabel.textColor = .secondaryLabel
        detailLabel.font = .preferredFont(forTextStyle: .footnote)
        detailLabel.textColor = .tertiaryLabel
        detailLabel.numberOfLines = 0

        progress.progress = 0
        progress.tintColor = QZTheme.accent

        let stack = UIStackView(arrangedSubviews: [titleLabel, stageLabel, progress, detailLabel])
        stack.axis = .vertical
        stack.spacing = 14
        view.addSubview(stack)
        stack.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 24),
            stack.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 20),
            stack.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -20),
        ])
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        guard !started else { return }
        started = true
        start()
    }

    private func start() {
        client.install(version: version) { [weak self] ev in
            guard let self else { return }
            self.stageLabel.text = self.stageName(ev.stage)
            if let p = ev.percent {
                self.progress.setProgress(Float(max(0, min(100, p))) / 100, animated: true)
            }
            var parts: [String] = []
            if let f = ev.file, !f.isEmpty { parts.append(f) }
            if let c = ev.current, let t = ev.total, t > 0 {
                parts.append("\(QZFormat.bytes(c)) / \(QZFormat.bytes(t))")
            }
            self.detailLabel.text = parts.joined(separator: " · ")
        } completion: { [weak self] result in
            guard let self else { return }
            switch result {
            case .success:
                self.progress.setProgress(1, animated: true)
                self.stageLabel.text = "安装完成"
                self.qzAlert("安装完成", "\(self.version) 已就绪，可在主页创建实例并启动。") {
                    self.dismiss(animated: true)
                }
            case .failure(let error):
                self.stageLabel.text = "安装失败"
                self.qzError(error)
            }
        }
    }

    private func stageName(_ stage: String) -> String {
        switch stage {
        case "manifest": return "获取版本清单"
        case "version-json": return "下载版本 JSON"
        case "client": return "下载客户端 jar"
        case "libraries": return "下载依赖库"
        case "asset-index": return "下载资源索引"
        case "assets": return "下载资源文件"
        case "done": return "完成"
        case "error": return "失败"
        default: return stage
        }
    }

    @objc private func close() {
        dismiss(animated: true)
    }
}
