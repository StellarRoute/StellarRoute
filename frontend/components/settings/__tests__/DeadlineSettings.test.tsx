import { fireEvent, render, screen } from "@testing-library/react";
import DeadlineSettings from "../DeadlineSettings";

describe("DeadlineSettings", () => {
  it("does not call onChange for empty input", () => {
    const onChange = jest.fn();
    render(<DeadlineSettings deadlineMinutes={10} onChange={onChange} />);

    const input = screen.getByLabelText(/custom deadline/i);
    fireEvent.change(input, { target: { value: "" } });

    expect(onChange).not.toHaveBeenCalled();
    expect(screen.getByRole("alert")).toBeInTheDocument();
  });

  it("rejects fractional minutes without truncating", () => {
    const onChange = jest.fn();
    render(<DeadlineSettings deadlineMinutes={10} onChange={onChange} />);

    const input = screen.getByLabelText(/custom deadline/i);
    fireEvent.change(input, { target: { value: "2.5" } });

    expect(onChange).not.toHaveBeenCalled();
    expect(screen.getByRole("alert")).toBeInTheDocument();
  });

  it("rejects out-of-bounds values", () => {
    const onChange = jest.fn();
    render(<DeadlineSettings deadlineMinutes={10} onChange={onChange} minMinutes={1} maxMinutes={60} />);

    const input = screen.getByLabelText(/custom deadline/i);
    fireEvent.change(input, { target: { value: "0" } });
    expect(onChange).not.toHaveBeenCalled();

    fireEvent.change(input, { target: { value: "61" } });
    expect(onChange).not.toHaveBeenCalled();
  });

  it("calls onChange with a valid custom value", () => {
    const onChange = jest.fn();
    render(<DeadlineSettings deadlineMinutes={10} onChange={onChange} />);

    const input = screen.getByLabelText(/custom deadline/i);
    fireEvent.change(input, { target: { value: "25" } });

    expect(onChange).toHaveBeenCalledWith(25);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("restores the committed value on blur after invalid input", () => {
    const onChange = jest.fn();
    render(<DeadlineSettings deadlineMinutes={10} onChange={onChange} />);

    const input = screen.getByLabelText(/custom deadline/i) as HTMLInputElement;
    fireEvent.change(input, { target: { value: "3.7" } });
    fireEvent.blur(input);

    expect(input.value).toBe("10");
    expect(onChange).not.toHaveBeenCalled();
  });
});
