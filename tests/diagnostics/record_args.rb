RecPair = Struct.new(:a, "b")
RecPoint = Data.define(:x, :y) do
  def sum
    x + y
  end
end
