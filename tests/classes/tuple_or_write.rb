class Lut
  TILE = [[1, 2], [3, 4]]

  def initialize
    @upd = {}
  end

  def setup
    @upd = {}
    (0..3).each do |i|
      bank = i & 1
      (((@upd[bank] ||= [])[i] ||= [nil, nil])[0] ||= []) << [i, i * 2]
    end
    p @upd
  end
end
Lut.new.setup
