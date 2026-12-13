module TcEmu
  class Cpu
    MODES = {
      ctl: [:imm, :zpg, nil],
      alu: [:ind_x, :zpg, :abs],
    }
    TABLE = []
    CLK_1, CLK_2, CLK_3 = (1..3).map { |i| i * 12 }

    def self.op(code, kind)
      mode = MODES[kind]
      TABLE[code] = [kind, mode ? mode.size : 0]
    end

    op(0, :ctl)
    op(2, :alu)

    def clocks = CLK_1 + CLK_2 + CLK_3
    def entry(i) = TABLE[i]
  end

  class Ppu
    NMT = { horizontal: [0, 0, 1, 1], vertical: [0, 1, 0, 1] }
    def table(mode) = NMT[mode]
    def cpu_modes = Cpu::MODES.size
  end
end

cpu = TcEmu::Cpu.new
puts cpu.clocks
p cpu.entry(0)
p cpu.entry(1)
p cpu.entry(2)
p TcEmu::Ppu.new.table(:vertical)
puts TcEmu::Ppu.new.cpu_modes
