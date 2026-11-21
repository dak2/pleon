class AttrOpBox
  def initialize
    @n = 0
  end

  def n = @n

  def n=(v)
    @n = v
  end
end

box = AttrOpBox.new
box.n += 1
s = "a"
s.size += 1
p box.n
