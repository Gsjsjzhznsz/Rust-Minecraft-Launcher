import UIKit

final class HomeViewController: UIViewController {
    private let tableView = UITableView(frame: .zero, style: .insetGrouped)
    private let refresh = UIRefreshControl()
    private var instances: [InstanceInfo] = []
    private var loading = false

    private var client: CoreClient { AppEnvironment.shared.client }

    override func viewDidLoad() {
        super.viewDidLoad()
        title = "Quartz"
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

        navigationItem.rightBarButtonItem = UIBarButtonItem(barButtonSystemItem: .add, target: self, action: #selector(addInstance))
        reload()
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        if !AppEnvironment.shared.hasAccount {
            title = "Quartz"
        }
        reload()
    }

    @objc private func reload() {
        guard !loading else { return }
        loading = true
        DispatchQueue.global().async { [weak self] in
            guard let self else { return }
            defer { DispatchQueue.main.async { self.loading = false } }
            do {
                let list = try self.client.instances()
                DispatchQueue.main.async {
                    self.instances = list
                    self.tableView.reloadData()
                    self.refresh.endRefreshing()
                }
            } catch {
                DispatchQueue.main.async {
                    self.refresh.endRefreshing()
                    self.qzError(error)
                }
            }
        }
    }

    @objc private func addInstance() {
        let alert = UIAlertController(title: "新建实例", message: "输入实例名和 Minecraft 版本", preferredStyle: .alert)
        alert.addTextField { $0.placeholder = "实例名" }
        alert.addTextField { $0.placeholder = "MC 版本，如 1.20.4"; $0.autocapitalizationType = .none }
        alert.addAction(UIAlertAction(title: "取消", style: .cancel))
        alert.addAction(UIAlertAction(title: "创建", style: .default) { [weak self, weak alert] _ in
            guard let self, let fields = alert?.textFields else { return }
            let name = fields[0].text?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            let mc = fields[1].text?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            guard !name.isEmpty, !mc.isEmpty else {
                self.qzAlert("实例名和版本不能为空")
                return
            }
            DispatchQueue.global().async {
                do {
                    _ = try self.client.createInstance(name: name, mcVersion: mc)
                    DispatchQueue.main.async { self.reload() }
                } catch {
                    DispatchQueue.main.async { self.qzError(error) }
                }
            }
        })
        present(alert, animated: true)
    }
}

extension HomeViewController: UITableViewDataSource, UITableViewDelegate {
    func tableView(_ tableView: UITableView, numberOfRowsInSection section: Int) -> Int {
        instances.count
    }

    func tableView(_ tableView: UITableView, cellForRowAt indexPath: IndexPath) -> UITableViewCell {
        let cell = tableView.dequeueReusableCell(withIdentifier: "cell", for: indexPath)
        let inst = instances[indexPath.row]
        var content = cell.defaultContentConfiguration()
        content.text = inst.name
        content.secondaryText = "\(inst.mcVersion) · Java \(inst.javaMajor) · \(inst.memoryMb) MB"
        content.secondaryTextProperties.color = .secondaryLabel
        cell.contentConfiguration = content
        cell.accessoryType = .disclosureIndicator
        return cell
    }

    func tableView(_ tableView: UITableView, didSelectRowAt indexPath: IndexPath) {
        tableView.deselectRow(at: indexPath, animated: true)
        guard AppEnvironment.shared.hasAccount else {
            tabBarController?.selectedIndex = 2
            return
        }
        let inst = instances[indexPath.row]
        let vc = LaunchViewController(version: inst.mcVersion, instanceID: inst.id)
        let nav = UINavigationController(rootViewController: vc)
        nav.modalPresentationStyle = .pageSheet
        present(nav, animated: true)
    }

    func tableView(_ tableView: UITableView, trailingSwipeActionsConfigurationForRowAt indexPath: IndexPath) -> UISwipeActionsConfiguration? {
        let inst = instances[indexPath.row]
        let launch = UIContextualAction(style: .normal, title: "启动") { [weak self] _, _, done in
            guard let self else { return done(false) }
            guard AppEnvironment.shared.hasAccount else {
                self.tabBarController?.selectedIndex = 2
                return done(false)
            }
            let vc = LaunchViewController(version: inst.mcVersion, instanceID: inst.id)
            let nav = UINavigationController(rootViewController: vc)
            self.present(nav, animated: true)
            done(true)
        }
        launch.backgroundColor = QZTheme.accent
        return UISwipeActionsConfiguration(actions: [launch])
    }
}
