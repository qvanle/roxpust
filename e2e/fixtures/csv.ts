// The AC-3 CSV fixtures (AC-3 "CSV files"), with a run tag in every title so reruns on one seed stay apart.
// stories-ok.csv: 5 rows whose column names differ from the fields; one in Review, one with the new label `ops`.
// stories-200.csv: 200 rows; row 87 names an assignee who is not a member.

export const OK_COLUMNS = ['Task', 'Notes', 'Bucket', 'Assigned to', 'Prio', 'Tags', 'Deadline', 'Project', 'Vikunja ID'];

export function storiesOk(tag: string) {
  return [
    OK_COLUMNS.join(','),
    `Rotate the logs ${tag},Keep 7 days,Ready,member1@example.test,high,infra,2026-12-20,Runbooks,VK-${tag}-101`,
    `Patch the kernel ${tag},,Review,@admin1,4,"infra, ops",,Runbooks,VK-${tag}-102`,
    `Write the restart runbook ${tag},Steps,Idea,,low,,,,VK-${tag}-103`,
    `Check the backups ${tag},,Done,member1,,ops,2026-12-01,,VK-${tag}-104`,
    `Tidy the dashboards ${tag},,Implementing,,medium,,,,VK-${tag}-105`,
  ].join('\n') + '\n';
}

export function stories200(tag: string) {
  const lines = ['title,status,assignee'];
  for (let i = 1; i <= 200; i++) lines.push(`Bulk ${tag} ${i},idea,${i === 87 ? 'nobody@example.test' : 'member1'}`);
  return lines.join('\n') + '\n';
}
