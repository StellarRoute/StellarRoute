import {
  getReceiptExplorerLinks,
  getReceiptExplorerUrl,
  getReceiptNetworkLabel,
  resolveReceiptNetwork,
} from "./receipt";

describe("receipt network resolution", () => {
  it.each([
    ["1", "Ethereum", "etherscan.io"],
    ["11155111", "Ethereum Sepolia", "sepolia.etherscan.io"],
    ["8453", "Base", "basescan.org"],
    ["84532", "Base Sepolia", "sepolia.basescan.org"],
    ["42161", "Arbitrum One", "arbiscan.io"],
    ["421614", "Arbitrum Sepolia", "sepolia.arbiscan.io"],
  ])("resolves %s to %s", (networkId, label, explorerHost) => {
    expect(resolveReceiptNetwork(networkId)).toEqual({
      id: networkId,
      label,
      explorerHost,
    });
    expect(getReceiptNetworkLabel(networkId)).toBe(label);
    expect(getReceiptExplorerUrl(networkId, "0xabc")).toBe(
      `https://${explorerHost}/tx/0xabc`,
    );
  });

  it("handles unknown networks without assigning another chain's explorer", () => {
    expect(resolveReceiptNetwork("999999")).toBeNull();
    expect(getReceiptNetworkLabel("999999")).toBe("Unknown network");
    expect(getReceiptExplorerUrl("999999", "0xabc")).toBeNull();
  });

  it("resolves source and destination links independently", () => {
    expect(
      getReceiptExplorerLinks({
        sourceNetworkId: "84532",
        sourceTxHash: "0xsource",
        destinationNetworkId: "421614",
        destinationTxHash: "0xdestination",
      }),
    ).toEqual({
      source: "https://sepolia.basescan.org/tx/0xsource",
      destination: "https://sepolia.arbiscan.io/tx/0xdestination",
    });
  });
});
