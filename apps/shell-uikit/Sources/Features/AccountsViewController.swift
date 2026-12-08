import UIKit

final class AccountsViewController: UIViewController {
    private let tableView = UITableView(frame: .zero, style: .insetGrouped)
    private var accounts: [AccountInfo] = []
    private var client: CoreClient { AppEnvironment.shared.client }

    override func viewDidLoad() {
        super.viewDidLoad()
        title = "账户"
        view.backgroundColor = QZTheme.background
        navigationItem.largeTitleDisplayMode = .always
        navigationController?.navigationBar.prefersLargeTitles = true
        navigationItem.rightBarButtonItem = UIBarButtonItem(barButtonSystemItem: .add, target: self, action: #selector(addAccount))

        tableView.dataSource = self
        tableView.delegate = self
        tableView.register(UITableViewCell.self, forCellReuseIdentifier: "cell")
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

    private func reload() {
        do {
            let payload = try client.accounts()
            accounts = payload.accounts
            tableView.reloadData()
        } catch {
            qzError(error)
        }
    }

    @objc private func addAccount() {
        let alert = UIAlertController(title: "添加离线账户", message: "微软/外置登录将在后续版本接入；当前可先使用离线账户。", preferredStyle: .alert)
        alert.addTextField { $0.placeholder = "游戏名"; $0.autocapitalizationType = .none }
        alert.addAction(UIAlertAction(title: "取消", style: .cancel))
        alert.addAction(UIAlertAction(title: "添加", style: .default) { [weak self, weak alert] _ in
            guard let self, let name = alert?.textFields?.first?.text else { return }
            DispatchQueue.global().async {
                do {
                    _ = try self.client.offlineLogin(name: name)
                    try AppEnvironment.shared.reloadAccounts()
                    DispatchQueue.main.async {
                        self.reload()
                        if (UIApplication.shared.delegate as? AppDelegate)?.window?.rootViewController is UINavigationController {
                            (UIApplication.shared.delegate as? AppDelegate)?.showMain()
                        }
                    }
                } catch {
                    DispatchQueue.main.async { self.qzError(error) }
                }
            }
        })
        present(alert, animated: true)
    }
}

extension AccountsViewController: UITableViewDataSource, UITableViewDelegate {
    func tableView(_ tableView: UITableView, numberOfRowsInSection section: Int) -> Int {
        accounts.count
    }

    func tableView(_ tableView: UITableView, cellForRowAt indexPath: IndexPath) -> UITableViewCell {
        let cell = tableView.dequeueReusableCell(withIdentifier: "cell", for: indexPath)
        let a = accounts[indexPath.row]
        var content = cell.defaultContentConfiguration()
        content.text = a.username
        content.secondaryText = "\(a.kind) · \(a.uuid.prefix(8))…"
        content.secondaryTextProperties.color = .secondaryLabel
        cell.contentConfiguration = content
        cell.accessoryType = a.selected ? .checkmark : .none
        return cell
    }

    func tableView(_ tableView: UITableView, didSelectRowAt indexPath: IndexPath) {
        tableView.deselectRow(at: indexPath, animated: true)
        let a = accounts[indexPath.row]
        DispatchQueue.global().async { [weak self] in
            guard let self else { return }
            do {
                let payload = try self.client.selectAccount(uuid: a.uuid)
                try AppEnvironment.shared.reloadAccounts()
                DispatchQueue.main.async {
                    self.accounts = payload.accounts
                    self.tableView.reloadData()
                }
            } catch {
                DispatchQueue.main.async { self.qzError(error) }
            }
        }
    }
}
