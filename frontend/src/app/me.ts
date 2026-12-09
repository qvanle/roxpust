import { useQuery } from '@tanstack/react-query';
import { api, setCsrfToken } from '../api/client';

/** The signed-in user (GET /v1/me). A 401 sends the browser to sign-in from the client middleware. */
export function useMe() {
  return useQuery({
    queryKey: ['me'],
    queryFn: async () => {
      const { data, error } = await api.GET('/v1/me');
      if (error || !data) throw new Error('not signed in');
      setCsrfToken(data.csrfToken);
      return data;
    },
    staleTime: 60_000,
    retry: false,
  });
}
