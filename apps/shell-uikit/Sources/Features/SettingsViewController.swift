import UIKit

final class SettingsViewController: UIViewController {
    private let tableView = UITableView(frame: .zero, style: .insetGrouped)
    private var settings: SettingsInfo?
    private var client: CoreClient { AppEnvironment.shared.client }

    override func viewDidLoad() {
        super.viewDidLoad()
        title = "设置"
        view.backgroundColor = QZTheme.background
        navigationItem.largeTitleDisplayMode = .always
        navigationController?.navigationBar.prefersLargeTitles = true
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
            settings = try client.settings()
            tableView.reloadData()
        } catch {
            qzError(error)
        }
    }

    private func update(_ body: [String: Any]) {
        DispatchQueue.global().async { [weak self] in
            guard let self else { return }
            do {
                let s = try self.client.updateSettings(body)
                DispatchQueue.main.async {
                    self.settings = s
                    self.tableView.reloadData()
                }
            } catch {
                DispatchQueue.main.async { self.qzError(error) }
            }
        }
    }
}

extension SettingsViewController: UITableViewDataSource, UITableViewDelegate {
    func numberOfSections(in tableView: UITableView) -> Int { 3 }

    func tableView(_ tableView: UITableView, titleForHeaderInSection section: Int) -> String? {
        switch section {
        case 0: return "环境"
        case 1: return "性能"
        default: return "JVM"
        }
    }

    func tableView(_ tableView: UITableView, numberOfRowsInSection section: Int) -> Int {
        switch section {
        case 0: return 2
        case 1: return 4
        default: return 2
        }
    }

    func tableView(_ tableView: UITableView, cellForRowAt indexPath: IndexPath) -> UITableViewCell {
        let cell = tableView.dequeueReusableCell(withIdentifier: "cell", for: indexPath)
        var content = cell.defaultContentConfiguration()
        content.secondaryTextProperties.color = .secondaryLabel

        if indexPath.section == 0 {
            if indexPath.row == 0 {
                content.text = "游戏目录"
                content.secondaryText = settings?.gameDir
                cell.selectionStyle = .none
            } else {
                content.text = "可用空间"
                content.secondaryText = QZFormat.bytes(settings?.freeBytes)
                cell.selectionStyle = .none
            }
        } else if indexPath.section == 1 {
            if indexPath.row == 0 {
                content.text = "内存分配"
                content.secondaryText = "\(settings?.memoryMb ?? 2048) MB"
                content.secondaryTextProperties.color = QZTheme.accent
            } else if indexPath.row == 1 {
                content.text = "下载线程"
                let n = settings?.downloadThreads ?? 0
                content.secondaryText = n == 0 ? "自动" : "\(n)"
                content.secondaryTextProperties.color = QZTheme.accent
            } else if indexPath.row == 2 {
                content.text = "版本隔离"
                let sw = UISwitch()
                sw.isOn = settings?.versionIsolation ?? false
                sw.addTarget(self, action: #selector(toggleIsolation(_:)), for: .valueChanged)
                cell.accessoryView = sw
            } else {
                content.text = "跳过完整性校验"
                let sw = UISwitch()
                sw.isOn = settings?.skipIntegrityCheck ?? false
                sw.addTarget(self, action: #selector(toggleSkipIntegrityCheck(_:)), for: .valueChanged)
                cell.accessoryView = sw
            }
        } else {
            if indexPath.row == 0 {
                content.text = "额外 JVM 参数"
                content.secondaryText = settings?.extraJvmArgs.joined(separator: " ") ?? ""
                content.secondaryTextProperties.color = .secondaryLabel
            } else {
                content.text = "微软登录"
                content.secondaryText = settings?.azureConfigured == true ? "已配置" : "未配置（后续接入）"
                content.secondaryTextProperties.color = .secondaryLabel
                cell.selectionStyle = .none
            }
        }
        cell.contentConfiguration = content
        return cell
    }

    func tableView(_ tableView: UITableView, didSelectRowAt indexPath: IndexPath) {
        tableView.deselectRow(at: indexPath, animated: true)
        guard let settings else { return }
        if indexPath.section == 1 && indexPath.row == 0 {
            let alert = UIAlertController(title: "内存分配", message: "MB（512-8192）", preferredStyle: .alert)
            alert.addTextField { $0.text = "\(settings.memoryMb)"; $0.keyboardType = .numberPad }
            alert.addAction(UIAlertAction(title: "取消", style: .cancel))
            alert.addAction(UIAlertAction(title: "保存", style: .default) { [weak self, weak alert] _ in
                guard let self, let text = alert?.textFields?.first?.text, let n = Int(text) else { return }
                self.update(["memoryMb": max(512, min(8192, n))])
            })
            present(alert, animated: true)
        } else if indexPath.section == 1 && indexPath.row == 1 {
            let sheet = UIAlertController(title: "下载线程", message: "自动 = 按 CPU 核数", preferredStyle: .actionSheet)
            for n in [0, 64, 128, 256, 512] {
                sheet.addAction(UIAlertAction(title: n == 0 ? "自动" : "\(n)", style: .default) { [weak self] _ in
                    self?.update(["downloadThreads": n])
                })
            }
            sheet.addAction(UIAlertAction(title: "取消", style: .cancel))
            if let pop = sheet.popoverPresentationController {
                pop.sourceView = tableView
                pop.sourceRect = tableView.rectForRow(at: indexPath)
            }
            present(sheet, animated: true)
        } else if indexPath.section == 2 && indexPath.row == 0 {
            let alert = UIAlertController(title: "额外 JVM 参数", message: "每行一个，或空格分隔", preferredStyle: .alert)
            alert.addTextField { $0.text = settings.extraJvmArgs.joined(separator: " ") }
            alert.addAction(UIAlertAction(title: "取消", style: .cancel))
            alert.addAction(UIAlertAction(title: "保存", style: .default) { [weak self, weak alert] _ in
                let text = alert?.textFields?.first?.text ?? ""
                let args = text.split(whereSeparator: { $0 == " " || $0 == "\n" }).map(String.init)
                self?.update(["extraJvmArgs": args])
            })
            present(alert, animated: true)
        }
    }

    @objc private func toggleIsolation(_ sw: UISwitch) {
        update(["versionIsolation": sw.isOn])
    }

    @objc private func toggleSkipIntegrityCheck(_ sw: UISwitch) {
        update(["skipIntegrityCheck": sw.isOn])
    }
}
