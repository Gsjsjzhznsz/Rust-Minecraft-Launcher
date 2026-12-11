import UIKit

final class VersionsViewController: UIViewController {
    private let tableView = UITableView(frame: .zero, style: .insetGrouped)
    private let refresh = UIRefreshControl()
    private let search = UISearchController(searchResultsController: nil)
    private var all: [VersionInfo] = []
    private var filtered: [VersionInfo] = []
    private var loading = false

    private var client: CoreClient { AppEnvironment.shared.client }

    override func viewDidLoad() {
        super.viewDidLoad()
        title = "版本"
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

        search.searchResultsUpdater = self
        search.obscuresBackgroundDuringPresentation = false
        search.searchBar.placeholder = "搜索版本"
        navigationItem.searchController = search
        navigationItem.hidesSearchBarWhenScrolling = false

        reload()
    }

    @objc private func reload() {
        guard !loading else { return }
        loading = true
        setLoading(true)
        DispatchQueue.global().async { [weak self] in
            guard let self else { return }
            let result: Result<VersionsPayload, Error> = Result { try self.client.versions() }
            DispatchQueue.main.async {
                self.loading = false
                self.setLoading(false)
                self.refresh.endRefreshing()
                switch result {
                case .success(let payload):
                    self.all = payload.versions
                    self.applyFilter()
                case .failure(let error):
                    self.qzError(error)
                }
            }
        }
    }

    private func setLoading(_ loading: Bool) {
        if loading {
            let spinner = UIActivityIndicatorView(style: .medium)
            spinner.startAnimating()
            navigationItem.rightBarButtonItem = UIBarButtonItem(customView: spinner)
        } else {
            navigationItem.rightBarButtonItem = nil
        }
    }

    private func applyFilter() {
        let q = search.searchBar.text?.trimmingCharacters(in: .whitespaces) ?? ""
        filtered = q.isEmpty ? all : all.filter { $0.id.localizedCaseInsensitiveContains(q) }
        tableView.reloadData()
    }
}

extension VersionsViewController: UISearchResultsUpdating {
    func updateSearchResults(for searchController: UISearchController) {
        applyFilter()
    }
}

extension VersionsViewController: UITableViewDataSource, UITableViewDelegate {
    func tableView(_ tableView: UITableView, numberOfRowsInSection section: Int) -> Int {
        filtered.count
    }

    func tableView(_ tableView: UITableView, cellForRowAt indexPath: IndexPath) -> UITableViewCell {
        let cell = tableView.dequeueReusableCell(withIdentifier: "cell", for: indexPath)
        let v = filtered[indexPath.row]
        var content = cell.defaultContentConfiguration()
        content.text = v.id
        content.secondaryText = typeName(v.type)
        content.secondaryTextProperties.color = .secondaryLabel
        cell.contentConfiguration = content
        cell.accessoryType = .disclosureIndicator
        return cell
    }

    private func typeName(_ type: String) -> String {
        switch type {
        case "release": return "正式版"
        case "snapshot": return "快照"
        case "old_beta": return "Beta"
        case "old_alpha": return "Alpha"
        default: return type
        }
    }

    func tableView(_ tableView: UITableView, didSelectRowAt indexPath: IndexPath) {
        tableView.deselectRow(at: indexPath, animated: true)
        let v = filtered[indexPath.row]
        qzConfirm("安装 \(v.id)？", "将下载版本 JSON、客户端 jar、依赖库和资源文件。") { [weak self] in
            guard let self else { return }
            let vc = InstallProgressViewController(version: v.id)
            let nav = UINavigationController(rootViewController: vc)
            if let sheet = nav.sheetPresentationController {
                sheet.detents = [.medium(), .large()]
                sheet.prefersGrabberVisible = true
            }
            self.present(nav, animated: true)
        }
    }
}
