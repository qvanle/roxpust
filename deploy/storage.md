# File storage (card #221)

Files live in a private S3-compatible bucket. Browsers send and fetch the bytes themselves, through URLs the app signs
after its access check: a PUT valid 15 minutes, a GET valid 5 minutes. The app reaches storage itself only to make the
bucket, check an upload arrived, and erase files.

## Settings

| Variable | Local stack (`compose.env`) | Production (R2, at the P5 switch-over) |
| --- | --- | --- |
| `ROX_STORAGE_ENDPOINT` | `http://minio:9000` | `https://<account-id>.r2.cloudflarestorage.com` |
| `ROX_STORAGE_PUBLIC` | `http://localhost:9000` | the same as the endpoint |
| `ROX_STORAGE_BUCKET` | `roxpust` | `roxpust` |
| `ROX_STORAGE_KEY`, `ROX_STORAGE_SECRET` | the MinIO root user | an R2 API token with Object Read & Write on this bucket only, sealed |
| `ROX_STORAGE_REGION` | `us-east-1` | `auto` |

`ROX_STORAGE_ENDPOINT` unset turns files off: their calls answer 503 `storage.unavailable`, and the rest of the app
works. `ROX_STORAGE_PUBLIC` is the address browsers use; it is signed into their URLs, so it must be exactly the
host they reach.

## The bucket

- **Private.** No public access and no r2.dev URL. Objects are read only through signed URLs.
- **Keys** are `p/<project id>/<file id>`.
- **CORS**, so the browser may PUT and GET from the app's pages:

  ```json
  [
    {
      "AllowedOrigins": ["https://roxpust.example.com"],
      "AllowedMethods": ["PUT", "GET", "HEAD"],
      "AllowedHeaders": ["content-type"],
      "MaxAgeSeconds": 3600
    }
  ]
  ```

  Locally MinIO allows `http://localhost:8080` (`MINIO_API_CORS_ALLOW_ORIGIN` in `compose.yaml`).
- **Size.** The app sets no limit. One PUT per file, so storage's single-upload ceiling applies (about 5 GB on R2).

## Clean-up

- `upload-expiry`, every 5 minutes: slots not completed in 15 minutes go, with any object that arrived.
- `orphan-files`, 03:40 UTC: doc files nothing names are marked, files orphaned for 30 days are erased, and objects
  no row names are removed once storage has held them an hour.

Moving roxpro's existing files into R2 is part of the P5 switch-over.
