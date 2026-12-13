module Emu
  WIDTH = 4

  module Mem
    SIZE = 8

    class Ram
      def initialize
        @cells = Array.new(SIZE, 0)
      end

      def peek(a) = @cells[a % SIZE]
      def poke(a, v) = @cells[a % SIZE] = v
    end
  end

  class Error < StandardError
  end

  class Cpu
    MASK = 0xff

    def initialize(ram)
      @ram = ram
      @acc = 0
    end

    def step(a)
      @acc = (@acc + @ram.peek(a) + WIDTH) & MASK
      raise Error, "overflow" if @acc > 200
      @acc
    end

    def self.make = Cpu.new(Mem::Ram.new)
  end
end

module Emu
  class Bus < Cpu
    def step(a) = super(a) + Mem::SIZE
  end
end

class Emu::Mem::Rom
  def size = 2
end

cpu = Emu::Cpu.make
ram = Emu::Mem::Ram.new
ram.poke(1, 5)
puts Emu::Cpu.new(ram).step(1)
puts cpu.step(3)
puts Emu::Bus.new(ram).step(1)
puts Emu::Mem::Rom.new.size
puts Emu::WIDTH + Emu::Cpu::MASK
puts cpu.is_a?(Emu::Cpu)
puts Emu::Mem::Ram
begin
  c = Emu::Cpu.new(ram)
  ram.poke(1, 199)
  c.step(1)
rescue Emu::Error => e
  puts "#{e.class}: #{e.message}"
end
