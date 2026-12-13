class Mem
  def initialize
    @ram = [0, 0, 0, 0]
    @flags = [true, false]
  end

  def run
    poke = @ram.method(:[]=)
    poke.call(1, 7)
    poke.call(6, 9)
    p @ram
    poke.call(-1, 5)
    p @ram
    same = { poke => 1 }
    p same.key?(@ram.method(:[]=))
    p same.key?(@ram.dup.method(:[]=))
    flag = @flags.method(:[]=)
    flag.call(3, true)
    p @flags
    begin
      poke.call(-20, 1)
    rescue IndexError => e
      p e.message
    end
    store(@ram.method(:[]=))
    p @ram
    store(method(:put))
    p gen([1, 2], 5)
    p gen([:a], :b)
  end

  def gen(a, v)
    m = a.method(:[]=)
    m.call(0, v)
    a
  end

  def put(addr, data)
    p [addr, data]
    addr
  end

  def store(poke)
    poke.call(0, 42) if poke
  end
end

Mem.new.run
