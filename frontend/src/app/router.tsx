import { createBrowserRouter, type RouteObject } from 'react-router';
import { BASENAME } from './base';
import { Shell } from '../shell/Shell';
import { InDevelopment, NotFound } from '../pages/Pages';
import { Home } from '../pages/Home';
import { ProjectEntry, ProjectLayout } from '../pages/ProjectLayout';
import { Settings } from '../pages/settings/Settings';
import { Profile } from '../pages/Profile';
import { Admin } from '../pages/Admin';
import { WikiHome, WikiLayout } from '../features/wiki/WikiLayout';
import { DocPage } from '../features/wiki/DocPage';
import { ArchivePage, TrashPage } from '../features/wiki/BinPages';
import { OverviewPage } from '../features/task/Overview';
import { TaskLayout } from '../features/task/TaskLayout';
import { WaitingPage } from '../features/task/Waiting';
import { BacklogPage } from '../features/task/Backlog';
import { CalendarPage } from '../features/task/Calendar';
import { SprintPage } from '../features/task/Sprint';
import { StoryHost } from '../features/task/StoryHost';
import { SearchPage } from '../features/search/SearchPage';

// "settings" and "admin" are reserved keys (FR-1.4.3), so these paths never meet a project
export const routes: RouteObject[] = [
  {
    element: <Shell />,
    children: [
      { index: true, element: <Home /> },
      { path: 'settings/profile', element: <Profile /> },
      { path: 'admin/*', element: <Admin /> },
      {
        path: ':key',
        element: <ProjectLayout />,
        children: [
          { index: true, element: <ProjectEntry /> },
          {
            path: 'wiki',
            element: <WikiLayout />,
            children: [
              { index: true, element: <WikiHome /> },
              { path: '-/archive', element: <ArchivePage /> },
              { path: '-/trash', element: <TrashPage /> },
              { path: ':ref', element: <DocPage /> },
            ],
          },
          {
            path: 'task',
            element: <TaskLayout />,
            children: [
              { index: true, element: <OverviewPage /> },
              { path: '-/backlog', element: <BacklogPage /> },
              { path: '-/waiting', element: <WaitingPage /> },
              { path: '-/calendar', element: <CalendarPage /> },
              { path: '-/sprint/:sprintId', element: <SprintPage view="board" /> },
              { path: '-/sprint/:sprintId/list', element: <SprintPage view="list" /> },
              { path: '-/sprint/:sprintId/report', element: <SprintPage view="report" /> },
              { path: ':ref', element: <StoryHost /> },
            ],
          },
          { path: 'search', element: <SearchPage /> },
          { path: 'agent/*', element: <InDevelopment tab="Agent" /> },
          { path: 'settings/*', element: <Settings /> },
          { path: '*', element: <NotFound /> },
        ],
      },
      { path: '*', element: <NotFound /> },
    ],
  },
];

export const router = () => createBrowserRouter(routes, { basename: BASENAME || undefined });
