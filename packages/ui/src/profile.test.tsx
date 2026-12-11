import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import {
  Breadcrumb,
  MasterDetail,
  Page,
  ProfileHeader,
  Tabs,
  TabsList,
  TabsTrigger,
} from "./index.ts";

describe("MasterDetail", () => {
  it("is the main landmark: the title, then the list in its navigation, then the detail", () => {
    const { container } = render(
      <MasterDetail
        title="Brigade"
        description="4 stations"
        status={<span>2 cooking</span>}
        label="Stations"
        master={<p>roster</p>}
      >
        <Page as="div">
          <p>profile</p>
        </Page>
      </MasterDetail>,
    );
    const main = screen.getByRole("main");
    const title = within(main).getByRole("heading", { level: 1, name: "Brigade" });
    const nav = within(main).getByRole("navigation", { name: "Stations" });
    expect(within(nav).getByText("roster")).toBeTruthy();
    expect(within(main).getByText("4 stations")).toBeTruthy();
    expect(within(main).getByText("2 cooking")).toBeTruthy();
    const detail = container.querySelector("[data-detail]") as HTMLElement;
    expect(within(detail).getByText("profile")).toBeTruthy();
    // The title leads, the list follows, the detail comes last: reading and tab order match the columns.
    expect(title.compareDocumentPosition(nav) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(nav.compareDocumentPosition(detail) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    // Only one main landmark: the detail page is a plain region inside it.
    expect(screen.getAllByRole("main")).toHaveLength(1);
  });

  it("gives the list column its own scroll and a hairline from the detail", () => {
    const { container } = render(
      <MasterDetail title="Brigade" label="Stations" master={<p>roster</p>}>
        <p>profile</p>
      </MasterDetail>,
    );
    const column = container.querySelector("[data-master]") as HTMLElement;
    expect(column.className).toContain("border-line-divider");
    expect(column.className).toContain("w-75");
    expect((container.querySelector("[data-master-body]") as HTMLElement).className).toContain(
      "overflow-y-auto",
    );
  });
});

describe("ProfileHeader", () => {
  it("names the profile with its heading, the role in its colour, the lede, the facts and the live state", () => {
    render(
      <ProfileHeader
        media={<span data-testid="avatar" />}
        title="Dev"
        station="developer"
        subtitle="Developer"
        description="Writes the code"
        status={<span>Cooking</span>}
        meta={<span>claude-code</span>}
      />,
    );
    const header = screen.getByRole("banner");
    expect(within(header).getByRole("heading", { level: 1, name: "Dev" })).toBeTruthy();
    expect(within(header).getByTestId("avatar")).toBeTruthy();
    expect(within(header).getByText("Developer").className).toContain("text-role-developer");
    expect(within(header).getByText("Writes the code")).toBeTruthy();
    expect(within(header).getByText("Cooking")).toBeTruthy();
    expect(within(header).getByText("claude-code")).toBeTruthy();
  });

  it("titles at the profile size, and as a second-level heading beside a list that holds the page's title", () => {
    render(<ProfileHeader title="QA" titleAs="h2" />);
    const heading = screen.getByRole("heading", { level: 2, name: "QA" });
    expect(heading.className).toContain("text-heading");
  });

  it("lines its content up with the page's frame: the page's inset, the gutter outside a page", () => {
    render(<ProfileHeader title="Dev" />);
    expect(screen.getByRole("banner").className).toContain(
      "px-[var(--fogon-page-inset,var(--fogon-page-gutter))]",
    );
  });

  it("reads an unknown role in neutral ink", () => {
    render(<ProfileHeader title="Sous" station="sous-chef" subtitle="Sous chef" />);
    expect(screen.getByText("Sous chef").className).toContain("text-ink-muted");
  });

  it("puts the way back above and the tabs on its bottom edge", () => {
    render(
      <Tabs defaultValue="recipe">
        <ProfileHeader
          title="Dev"
          breadcrumb={
            <Breadcrumb items={[{ label: "Brigade", href: "/brigade" }, { label: "Dev" }]} />
          }
          tabs={
            <TabsList variant="header">
              <TabsTrigger value="recipe">Recipe</TabsTrigger>
            </TabsList>
          }
        />
      </Tabs>,
    );
    const header = screen.getByRole("banner");
    const trail = within(header).getByRole("navigation", { name: "Breadcrumb" });
    const tabs = within(header).getByRole("tablist");
    const heading = within(header).getByRole("heading", { level: 1 });
    expect(trail.compareDocumentPosition(heading) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(heading.compareDocumentPosition(tabs) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });
});
