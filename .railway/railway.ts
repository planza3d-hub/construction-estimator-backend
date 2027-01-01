// The whole hosted project in one file: database, 15 services and the web app.
// Preview with `railway config plan`, create or update with `railway config apply`.
// Step by step: docs/deploy-railway.md
//
// Removing something here removes it on Railway, data included. Read the plan
// before confirming.
import { defineRailway, github, group, postgres, project, service, volume } from "railway/iac";

const DOMAIN = "planza3d.com";
const WEB_ORIGIN = `https://${DOMAIN}`;
const BACKEND = "planza3d-hub/construction-estimator-backend";
const FRONTEND = "planza3d-hub/construction-estimator-frontend";
const ADMIN_EMAIL = "admin@example.com"; // first sign-in; change before the first apply
const REGION = "asia-southeast1-eqsg3a"; // Singapore, the nearest to India
const DAILY: ("DAILY" | "WEEKLY")[] = ["DAILY", "WEEKLY"];

export default defineRailway(() => {
  const db = postgres("Postgres", { region: REGION, volume: { region: REGION, backupSchedules: DAILY } });
  const files = volume("uploaded-files", { region: REGION, sizeMB: 5000 });

  const helped = volume("help-files", { region: REGION, sizeMB: 5000 });
  const permits = volume("permit-files", { region: REGION, sizeMB: 5000 });
  const films = volume("visit-files", { region: REGION, sizeMB: 50000 });

  const DATABASE_URL = db.env.DATABASE_URL;
  const address = (name: string, port: number) => `http://${name}.railway.internal:${port}`;
  const URLS = {
    IDENTITY_URL: address("identity", 8101),
    PROJECTS_URL: address("projects", 8102),
    CAD_URL: address("cad", 8103),
    PRICING_URL: address("pricing", 8104),
    ESTIMATION_URL: address("estimation", 8105),
    DESIGN_URL: address("design", 8106),
    PLANNER_URL: address("planner", 8109),
    MARKETING_URL: address("marketing", 8107),
    WORKS_URL: address("works", 8108),
    DOCUMENTS_URL: address("documents", 8110),
    VISITS_URL: address("visits", 8111),
    TRENDS_URL: address("trends", 8112),
    SUPPORT_URL: address("support", 8113),
    STRUCTURE_URL: address("structure", 8114),
    PERMIT_URL: address("permit", 8115),
  };
  const common = {
    replicas: { [REGION]: 1 },
    healthcheckTimeout: 120,
    deploy: { restartPolicyType: "ON_FAILURE" as const, restartPolicyMaxRetries: 10, drainingSeconds: 20 },
  };
  // Each service compiles only itself and rebuilds only when backend code changes.
  const code = (dockerfilePath = "Dockerfile") => ({
    source: github(BACKEND, { branch: "main", rootDirectory: "backend" }),
    build: { builder: "DOCKERFILE" as const, dockerfilePath, watchPatterns: ["/backend/**"] },
  });

  // The two shared secrets are made once by Railway; nobody has to type them.
  const gateway = service("gateway", {
    ...code(),
    ...common,
    healthcheck: "/api/v1/health",
    env: {
      SERVICE: "gateway",
      PACKAGE: "gateway",
      PORT: "8080",
      GATEWAY_BIND_ADDR: "[::]",
      BEHIND_PROXY: "true",
      CORS_ORIGINS: WEB_ORIGIN,
      JWT_SECRET: { generator: "${{secret(64)}}" },
      INTERNAL_KEY: { generator: "${{secret(64)}}" },
      ...URLS,
    },
  });
  // Private services: no public address.
  const inner = (program: string, port: number, portKey: string) => ({
    SERVICE: program,
    PACKAGE: program,
    PORT: String(port),
    [portKey]: String(port),
    BIND_ADDR: "[::]",
    JWT_SECRET: gateway.env.JWT_SECRET,
    INTERNAL_KEY: gateway.env.INTERNAL_KEY,
    ...URLS,
  });

  const identity = service("identity", {
    ...code(),
    ...common,
    healthcheck: "/health",
    env: {
      ...inner("identity-service", 8101, "IDENTITY_PORT"),
      DATABASE_URL,
      ADMIN_EMAIL,
      ADMIN_PASSWORD: { generator: "${{secret(20)}}" },
    },
  });
  const projects = service("projects", {
    ...code(),
    ...common,
    healthcheck: "/health",
    volumeMounts: { "/app/data": { ...files, backupSchedules: DAILY } },
    env: {
      ...inner("projects-service", 8102, "PROJECTS_PORT"),
      DATABASE_URL,
      STORAGE_DIR: "/app/data/files",
      RAILWAY_RUN_UID: "0", // Railway volumes belong to root
    },
  });
  const cad = service("cad", {
    ...code("Dockerfile.cad"),
    ...common,
    healthcheck: "/health",
    env: inner("cad-service", 8103, "CAD_PORT"),
  });
  const pricing = service("pricing", {
    ...code(),
    ...common,
    healthcheck: "/health",
    env: { ...inner("pricing-service", 8104, "PRICING_PORT"), DATABASE_URL },
  });
  const estimation = service("estimation", {
    ...code(),
    ...common,
    healthcheck: "/health",
    env: inner("estimation-service", 8105, "ESTIMATION_PORT"),
  });
  const design = service("design", {
    ...code(),
    ...common,
    healthcheck: "/health",
    env: inner("design-service", 8106, "DESIGN_PORT"),
  });
  const planner = service("planner", {
    ...code(),
    ...common,
    healthcheck: "/health",
    env: inner("planner-service", 8109, "PLANNER_PORT"),
  });
  const marketing = service("marketing", {
    ...code(),
    ...common,
    healthcheck: "/health",
    env: {
      ...inner("marketing-service", 8107, "MARKETING_PORT"),
      DATABASE_URL,
      // Facebook, WhatsApp, Google and Sarvam send their news to this address.
      PUBLIC_API_URL: `${WEB_ORIGIN}/api/v1`,
      CORS_ORIGINS: WEB_ORIGIN,
    },
  });
  const documents = service("documents", {
    ...code(),
    ...common,
    healthcheck: "/health",
    env: { ...inner("documents-service", 8110, "DOCUMENTS_PORT"), DATABASE_URL },
  });
  // The films become 3D homes on a machine with a graphics card, outside Railway.
  const visits = service("visits", {
    ...code(),
    ...common,
    healthcheck: "/health",
    volumeMounts: { "/app/data": { ...films, backupSchedules: DAILY } },
    env: {
      ...inner("visits-service", 8111, "VISITS_PORT"),
      DATABASE_URL,
      STORAGE_DIR: "/app/data/files",
      RAILWAY_RUN_UID: "0",
      BUILDER_KEY: { generator: "${{secret(64)}}" },
    },
  });
  // Keeps one small file; without a disk it is read again after a new release.
  const trends = service("trends", {
    ...code(),
    ...common,
    healthcheck: "/health",
    env: inner("trends-service", 8112, "TRENDS_PORT"),
  });
  // WhatsApp and the mail server are connected in the app, not here.
  const support = service("support", {
    ...code(),
    ...common,
    healthcheck: "/health",
    volumeMounts: { "/app/data": { ...helped, backupSchedules: DAILY } },
    env: { ...inner("support-service", 8113, "SUPPORT_PORT"), PUBLIC_WEB_URL: WEB_ORIGIN, DATABASE_URL, STORAGE_DIR: "/app/data/files", RAILWAY_RUN_UID: "0" },
  });
  const structure = service("structure", {
    ...code(),
    ...common,
    healthcheck: "/health",
    env: { ...inner("structure-service", 8114, "STRUCTURE_PORT"), DATABASE_URL },
  });
  const permit = service("permit", {
    ...code(),
    ...common,
    healthcheck: "/health",
    volumeMounts: { "/app/data": { ...permits, backupSchedules: DAILY } },
    env: { ...inner("permit-service", 8115, "PERMIT_PORT"), DATABASE_URL, STORAGE_DIR: "/app/data/files", RAILWAY_RUN_UID: "0" },
  });
  const works = service("works", {
    ...code(),
    ...common,
    healthcheck: "/health",
    env: { ...inner("works-service", 8108, "WORKS_PORT"), DATABASE_URL },
  });
  // The only part visitors reach. It passes /api/v1 on to the gateway.
  const web = service("web", {
    ...common,
    source: github(FRONTEND, { branch: "main" }),
    build: { builder: "DOCKERFILE", dockerfilePath: "Dockerfile" },
    healthcheck: "/login",
    domains: [{ domain: DOMAIN, port: 3000 }],
    env: {
      PORT: "3000",
      NEXT_PUBLIC_SITE_URL: WEB_ORIGIN,
      NEXT_PUBLIC_APP_NAME: "Planza3D",
      API_INTERNAL_URL: address("gateway", 8080),
    },
  });

  return project("construction-estimator", {
    // Typed in on Railway's page, never in this file.
    variables: { ignore: ["design/ANTHROPIC_API_KEY", "planner/ANTHROPIC_API_KEY", "marketing/ANTHROPIC_API_KEY", "documents/ANTHROPIC_API_KEY", "visits/ANTHROPIC_API_KEY", "trends/PEXELS_API_KEY"] },
    resources: [web, group("Backend", [gateway, identity, projects, cad, pricing, estimation, design, marketing, works, planner, documents, visits, trends, support, structure, permit]), group("Data", [db, files, films, helped, permits])],
  });
});
