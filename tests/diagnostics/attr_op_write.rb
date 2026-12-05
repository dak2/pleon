class AttrOpBox
  def initialize
    @n = 0
  end

  def n = @n

  def n=(v)
    @n = v
  end

  def tag = 1

  def tag=(v)
  end
end

box = AttrOpBox.new
box.n += 1
box.tag += 1
s = "a"
s.size += 1
p box.n
