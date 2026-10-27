namespace HIS.Server.Service.M02
{
    public interface IM02F00720Service
    {
        Task<long> Save(PrescriptionRequest r);
    }

    public class M02F00720Service : IM02F00720Service
    {
        private readonly HIS_DBContext _db;

        public M02F00720Service(HIS_DBContext db)
        {
            _db = db;
        }

        public async Task<long> Save(PrescriptionRequest r)
        {
            var entity = new M02_Prescription { Frequency = r.Frequency };
            _db.Add(entity);
            await _db.SaveChangesAsync();
            return entity.PrescriptionID;
        }
    }
}
