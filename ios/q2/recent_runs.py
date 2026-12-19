"""Compact Actions summary. Keep the full release and timing history in git."""
import html
import json
import os
from pathlib import Path
import re
import urllib.parse
import urllib.request


def render(notes, runs, current, repo, status):
    summaries = {}
    for section in notes.split('## Quartz iOS · ')[1:]:
        version, _, body = section.partition('\n')
        bullet = next((line[2:] for line in body.splitlines() if line.startswith('- ')), '')
        summaries.setdefault(version.strip(), bullet)
    rows = ['## 新架构 · 最近五次构建', '', '| 运行 | 版本 | 结果 | 改动 |', '|---|---|---|---|']
    labels = {'success': '通过', 'failure': '失败', 'cancelled': '取消',
              'in_progress': '运行中', 'queued': '排队中'}
    for run in runs[:5]:
        title = run.get('display_title') or ''
        tag = re.search(r'Q[0-9]+[A-Z]*', title)
        version = tag.group() if tag else '—'
        detail = summaries.get(version) or title.split('：')[-1]
        detail = html.escape(detail[:88].replace('|', '／').replace('\n', ' ')) + ('…' if len(detail)>88 else '')
        result = status if run['id']==current else run.get('conclusion') or run['status']
        link = f"https://github.com/{repo}/actions/runs/{run['id']}"
        rows.append(f"| [#{run['run_number']}]({link}) | {version} | {labels.get(result,result)} | {detail} |")
    return '\n'.join(rows)


if __name__ == '__main__':
    env = os.environ
    repo, current = env['GITHUB_REPOSITORY'], int(env['GITHUB_RUN_ID'])
    params = urllib.parse.urlencode({'branch':env['GITHUB_REF_NAME'], 'per_page':5})
    url = f"https://api.github.com/repos/{repo}/actions/workflows/new-architecture.yml/runs?{params}"
    notes = Path('ios/BUILD_NOTES.md').read_text()
    try:
        request = urllib.request.Request(url, headers={'Authorization':'Bearer '+env['GH_TOKEN']})
        with urllib.request.urlopen(request,timeout=8) as response:
            runs = json.load(response)['workflow_runs']
        if not any(r['id']==current for r in runs):
            runs.insert(0, {'id':current,'run_number':env['GITHUB_RUN_NUMBER'],
                            'display_title':notes.split('## Quartz iOS · ')[1].splitlines()[0]})
        print(render(notes,runs,current,repo,env['BUILD_STATUS']))
    except (OSError,ValueError,KeyError,IndexError):
        print('## 新架构 · 历史查询暂不可用\n\n最近五条版本记录（非运行状态）\n')
        for section in notes.split('## Quartz iOS · ')[1:6]:
            print('-',section.splitlines()[0],next((x[2:90] for x in section.splitlines() if x.startswith('- ')), ''))
