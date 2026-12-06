class MapWantHash
  def initialize
    @a = []
  end
  def go
    h = { 1 => [1, 2] }
    @a = [0, 1].map { |i| h[1] }
    p @a
    @a = (0..1).map { |i| h[1] }
    p @a
  end
end
MapWantHash.new.go
