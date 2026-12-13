class Tap
  def put(addr, data)
    addr + data
  end

  def add(w)
    w
  end

  def run
    m = method(:put)
    add(m)
  end
end

Tap.new.run
