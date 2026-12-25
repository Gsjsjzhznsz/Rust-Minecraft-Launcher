"""Group all available workflow runs by the current numbered phase."""
import html
import json
import os
from pathlib import Path
import re
import urllib.parse
import urllib.request


def build_tag(text):
    match = re.search(r'(?<![A-Za-z0-9])(Q[0-9]+)[A-Z]*(?![A-Za-z0-9])', text or '')
    return (match[1], match[0]) if match else ('', '')


def render(notes, runs, current, repo, status):
    summaries = {}
    for section in notes.split('## Quartz iOS · ')[1:]:
        version, _, body = section.partition('\n')
        bullet = next((line[2:] for line in body.splitlines() if line.startswith('- ')), '')
        summaries.setdefault(version.strip(), bullet)
    phase, tag = build_tag(next(iter(summaries)))
    rows = [f'## 新架构 · {phase} 全阶段构建', '', '| 运行 | 版本 | 结果 | 改动 |', '|---|---|---|---|']
    labels = {'success':'通过', 'failure':'失败', 'cancelled':'取消',
              'in_progress':'运行中', 'queued':'排队中'}
    seen = set()
    for run in runs:
        title = run.get('display_title') or ''
        group, version = build_tag(tag if run['id']==current else title)
        if group != phase or run['id'] in seen:
            continue
        seen.add(run['id'])
        detail = summaries.get(version) or title.split('：')[-1]
        detail = html.escape(detail.replace('|','／').replace('\n',' '))
        result = status if run['id']==current else run.get('conclusion') or run['status']
        link = f"https://github.com/{repo}/actions/runs/{run['id']}"
        rows.append(f"| [#{run['run_number']}]({link}) | {version} | {labels.get(result,result)} | {detail} |")
    return '\n'.join(rows)


def history(env):
    page = 1
    while True:
        params = urllib.parse.urlencode({'branch':env['GITHUB_REF_NAME'], 'per_page':100, 'page':page})
        url = f"https://api.github.com/repos/{env['GITHUB_REPOSITORY']}/actions/workflows/new-architecture.yml/runs?{params}"
        request = urllib.request.Request(url, headers={'Authorization':'Bearer '+env['GH_TOKEN']})
        with urllib.request.urlopen(request,timeout=8) as response:
            data = json.load(response)
        yield from data['workflow_runs']
        if not data['workflow_runs'] or page*100 >= data['total_count']:
            return
        page += 1


if __name__ == '__main__':
    env = os.environ
    current = int(env['GITHUB_RUN_ID'])
    notes = Path('ios/BUILD_NOTES.md').read_text()
    runs = [{'id':current, 'run_number':env['GITHUB_RUN_NUMBER']}]
    try:
        runs.extend(history(env))
        print(render(notes,runs,current,env['GITHUB_REPOSITORY'],env['BUILD_STATUS']))
    except (OSError,ValueError,KeyError,IndexError):
        sections = notes.split('## Quartz iOS · ')[1:]
        phase = build_tag(sections[0])[0]
        print(f'## 新架构 · {phase} 版本记录（运行状态暂不可用）\n')
        for section in sections:
            version = section.splitlines()[0]
            if build_tag(version)[0] == phase:
                print('-',version,next((x[2:] for x in section.splitlines() if x.startswith('- ')), ''))
