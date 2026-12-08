import UIKit

final class LogsViewController: UIViewController {
    private let tableView = UITableView(frame: .zero, style: .insetGrouped)
    private let refresh = UIRefreshControl()
    private var logs: [LogEntry] = []
    private var client: CoreClient { AppEnvironment.shared.client }

    override func viewDidLoad() {
        super.viewDidLoad()
        title = "日志"
        view.backgroundColor = QZTheme.background
        navigationItem.largeTitleDisplayMode = .always
        navigationController?.navigationBar.prefersLargeTitles = true

        tableView.dataSource = self
        tableView.delegate = self
        tableView.register(UITableViewCell.self, forCellReuseIdentifier: "cell")
        tableView.refreshControl = refresh
        refresh.addTarget(self, action: #selector(reload), for: .valueChanged)
        view.addSubview(tableView)
        tableView.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            tableView.topAnchor.constraint(equalTo: view.topAnchor),
            tableView.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            tableView.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            tableView.bottomAnchor.constraint(equalTo: view.bottomAnchor),
        ])
        reload()
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        reload()
    }

    @objc private func reload() {
        do {
            logs = try client.logs().logs
            tableView.reloadData()
        } catch {
            qzError(error)
        }
        refresh.endRefreshing()
    }
}

extension LogsViewController: UITableViewDataSource, UITableViewDelegate {
    func tableView(_ tableView: UITableView, numberOfRowsInSection section: Int) -> Int {
        logs.count
    }

    func tableView(_ tableView: UITableView, cellForRowAt indexPath: IndexPath) -> UITableViewCell {
        let cell = tableView.dequeueReusableCell(withIdentifier: "cell", for: indexPath)
        let log = logs[indexPath.row]
        var content = cell.defaultContentConfiguration()
        content.text = log.name
        content.secondaryText = "\(QZFormat.bytes(log.size)) · \(QZFormat.date(log.modified))"
        content.secondaryTextProperties.color = .secondaryLabel
        cell.contentConfiguration = content
        cell.accessoryType = .disclosureIndicator
        return cell
    }

    func tableView(_ tableView: UITableView, didSelectRowAt indexPath: IndexPath) {
        tableView.deselectRow(at: indexPath, animated: true)
        let log = logs[indexPath.row]
        DispatchQueue.global().async { [weak self] in
            guard let self else { return }
            do {
                let detail = try self.client.readLog(name: log.name)
                DispatchQueue.main.async {
                    self.navigationController?.pushViewController(LogDetailViewController(detail: detail), animated: true)
                }
            } catch {
                DispatchQueue.main.async { self.qzError(error) }
            }
        }
    }
}

final class LogDetailViewController: UIViewController {
    private let detail: LogDetail
    private let textView = UITextView()

    init(detail: LogDetail) {
        self.detail = detail
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        title = detail.name
        view.backgroundColor = QZTheme.background
        textView.text = detail.text
        textView.font = QZTheme.mono
        textView.textColor = .label
        textView.backgroundColor = .secondarySystemGroupedBackground
        textView.isEditable = false
        textView.alwaysBounceVertical = true
        view.addSubview(textView)
        textView.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            textView.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
            textView.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            textView.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            textView.bottomAnchor.constraint(equalTo: view.bottomAnchor),
        ])
        navigationItem.rightBarButtonItem = UIBarButtonItem(barButtonSystemItem: .action, target: self, action: #selector(share))
    }

    @objc private func share() {
        let vc = UIActivityViewController(activityItems: [detail.text], applicationActivities: nil)
        vc.popoverPresentationController?.barButtonItem = navigationItem.rightBarButtonItem
        present(vc, animated: true)
    }
}
