class MoBus
  def initialize
    @ram = [0] * 4
    @fetch = [nil] * 6
    @store = [nil] * 6
    @fetch[0] = @ram
    @fetch[1] = @ram
    @fetch[4] = method(:peek_hi)
    @fetch[5] = MoBus.method(:peek_lo)
    @store[0] = method(:poke_ram)
    @store[1] = method(:poke_ram)
    @store[4] = MoBus.method(:poke_nop)
    @store[5] = MoBus.method(:poke_nop)
  end

  def map(addr, peek, poke)
    @fetch[addr] = peek
    @store[addr] = poke
  end

  def peek_hi(addr)
    addr * 100
  end

  def self.peek_lo(addr)
    addr - 1
  end

  def poke_ram(addr, data)
    @ram[addr % 4] = data
  end

  def self.poke_nop(_addr, _data)
  end

  def read(addr)
    @fetch[addr][addr]
  end

  def write(addr, data)
    @store[addr][addr, data]
  end
end

class MoChan
  def initialize(scale)
    @scale = scale
  end

  def out(x)
    x * @scale
  end
end

class MoLoud < MoChan
  def out(x)
    x * @scale * 10
  end
end

def mo_twice(x)
  x * 2
end

def mo_apply(f, x)
  f.call(x)
end

bus = MoBus.new
quiet = MoChan.new(2)
loud = MoLoud.new(3) #: MoChan
bus.map(2, quiet.method(:out), bus.method(:poke_ram))
bus.map(3, loud.method(:out), MoBus.method(:poke_nop))
bus.write(1, 7)
bus.write(4, 9)
puts bus.read(0)
puts bus.read(1)
puts bus.read(2)
puts bus.read(3)
puts bus.read(4)
puts bus.read(5)
puts mo_apply(method(:mo_twice), 21)
peek = bus.method(:peek_hi)
puts peek[3] + peek.call(1)
held = [nil] * 2 #: Array[Integer?]
held[0] = 5
p held
